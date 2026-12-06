use wm::proto::*;

fn all_requests() -> Vec<Request<'static>> {
    vec![
        Request::Create {
            w: 640,
            h: 480,
            title: "hello",
        },
        Request::Create {
            w: 1,
            h: 1,
            title: "",
        },
        Request::Resize {
            id: 3,
            w: 10,
            h: 20,
        },
        Request::Damage {
            id: 3,
            x: 1,
            y: 2,
            w: 3,
            h: 4,
        },
        Request::Raise { id: u32::MAX },
        Request::Lower { id: 1 },
        Request::Close { id: 9 },
        Request::SetTitle {
            id: 4,
            title: "naïve ✓",
        },
        Request::Move {
            id: 5,
            x: -10,
            y: i32::MIN,
        },
    ]
}

fn all_events() -> Vec<Event> {
    vec![
        Event::Key {
            id: 1,
            key: KeyCode::Char('é'),
            mods: MOD_SHIFT | MOD_CTRL | MOD_ALT,
            pressed: true,
        },
        Event::Key {
            id: 1,
            key: KeyCode::Escape,
            mods: 0,
            pressed: false,
        },
        Event::Pointer {
            id: 2,
            kind: PointerKind::Down,
            x: -5,
            y: 7,
            buttons: 5,
        },
        Event::Pointer {
            id: 2,
            kind: PointerKind::Move,
            x: i32::MAX,
            y: i32::MIN,
            buttons: 0,
        },
        Event::Focus {
            id: 3,
            gained: true,
        },
        Event::CloseRequested { id: 4 },
    ]
}

#[test]
fn round_trips() {
    let mut b = [0u8; MAX_MSG];
    for r in all_requests() {
        let n = r.encode(&mut b).unwrap();
        assert_eq!(Request::decode(&b[..n]), Ok(r));
    }
    for e in all_events() {
        let n = e.encode(&mut b).unwrap();
        assert_eq!(Event::decode(&b[..n]), Ok(e));
    }
    for r in [
        Reply::Ok,
        Reply::Created { id: 8 },
        Reply::Err(WmError::NotOwner),
        Reply::Err(WmError::OffScreen),
        Reply::Err(WmError::BadTitle),
    ] {
        let n = r.encode(&mut b).unwrap();
        assert_eq!(Reply::decode(&b[..n]), Ok(r));
    }
    for k in [
        KeyCode::Backspace,
        KeyCode::Delete,
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Home,
        KeyCode::End,
        KeyCode::Tab,
        KeyCode::Enter,
        KeyCode::Escape,
        KeyCode::Char('a'),
        KeyCode::Char('\u{10ffff}'),
    ] {
        assert_eq!(KeyCode::from_u32(k.to_u32().unwrap()), Ok(k));
    }
}

#[test]
fn every_truncation_and_extension_is_rejected() {
    let mut b = [0u8; MAX_MSG];
    for r in all_requests() {
        let n = r.encode(&mut b).unwrap();
        for cut in 0..n {
            assert!(Request::decode(&b[..cut]).is_err(), "{r:?} cut {cut}");
        }
        b[n] = 0;
        assert_eq!(Request::decode(&b[..n + 1]), Err(WireError::Trailing));
    }
    for e in all_events() {
        let n = e.encode(&mut b).unwrap();
        for cut in 0..n {
            assert!(Event::decode(&b[..cut]).is_err());
        }
        assert_eq!(Event::decode(&b[..n + 1]), Err(WireError::Trailing));
    }
    assert_eq!(Reply::decode(&[0x80, 0]), Err(WireError::Trailing));
    assert_eq!(Reply::decode(&[0x81, 1, 0]), Err(WireError::Truncated));
}

#[test]
fn small_output_buffers_report_no_space() {
    for r in all_requests() {
        let mut big = [0u8; MAX_MSG];
        let n = r.encode(&mut big).unwrap();
        for size in 0..n {
            let mut small = vec![0u8; size];
            assert_eq!(
                r.encode(&mut small),
                Err(WireError::NoSpace),
                "{r:?} in {size}"
            );
        }
    }
}

#[test]
fn opcode_spaces_do_not_overlap() {
    let mut b = [0u8; MAX_MSG];
    for r in all_requests() {
        let n = r.encode(&mut b).unwrap();
        assert_eq!(Event::decode(&b[..n]), Err(WireError::BadOp));
        assert_eq!(Reply::decode(&b[..n]), Err(WireError::BadOp));
    }
    assert_eq!(Request::decode(&[0]), Err(WireError::BadOp));
    assert_eq!(Request::decode(&[9, 0, 0, 0, 0]), Err(WireError::BadOp));
    assert_eq!(Request::decode(&[]), Err(WireError::Truncated));
}

#[test]
fn titles_are_validated_both_ways() {
    let mut b = [0u8; MAX_MSG];
    let long = "x".repeat(MAX_TITLE + 1);
    assert_eq!(
        Request::Create {
            w: 1,
            h: 1,
            title: &long
        }
        .encode(&mut b),
        Err(WireError::TooLong)
    );
    let ok = "x".repeat(MAX_TITLE);
    assert!(
        Request::Create {
            w: 1,
            h: 1,
            title: &ok
        }
        .encode(&mut b)
        .is_ok()
    );
    assert_eq!(
        Request::SetTitle {
            id: 1,
            title: "a\nb"
        }
        .encode(&mut b),
        Err(WireError::BadString)
    );
    assert_eq!(
        Request::SetTitle {
            id: 1,
            title: "a\0b"
        }
        .encode(&mut b),
        Err(WireError::BadString)
    );
    // Hand-built wire bytes: length byte over the limit, non-UTF-8, NUL, DEL-range C1 control.
    let mut m = vec![7u8, 1, 0, 0, 0, (MAX_TITLE + 1) as u8];
    m.extend(std::iter::repeat_n(b'a', MAX_TITLE + 1));
    assert_eq!(Request::decode(&m), Err(WireError::TooLong));
    assert_eq!(
        Request::decode(&[7, 1, 0, 0, 0, 2, 0xff, 0xfe]),
        Err(WireError::BadString)
    );
    assert_eq!(
        Request::decode(&[7, 1, 0, 0, 0, 1, 0]),
        Err(WireError::BadString)
    );
    assert_eq!(
        Request::decode(&[7, 1, 0, 0, 0, 2, 0xc2, 0x85]),
        Err(WireError::BadString)
    );
    // Title length byte claims more than is present.
    assert_eq!(
        Request::decode(&[7, 1, 0, 0, 0, 5, b'a']),
        Err(WireError::Truncated)
    );
}

#[test]
fn keys_flags_and_enums_are_validated() {
    let mut b = [0u8; MAX_MSG];
    assert_eq!(
        Event::Key {
            id: 1,
            key: KeyCode::Char('\n'),
            mods: 0,
            pressed: true
        }
        .encode(&mut b),
        Err(WireError::BadKey)
    );
    assert_eq!(
        Event::Key {
            id: 1,
            key: KeyCode::Char('a'),
            mods: 8,
            pressed: true
        }
        .encode(&mut b),
        Err(WireError::BadFlag)
    );
    assert_eq!(
        Event::Pointer {
            id: 1,
            kind: PointerKind::Up,
            x: 0,
            y: 0,
            buttons: 8
        }
        .encode(&mut b),
        Err(WireError::BadFlag)
    );
    let key = |k: u32, m: u8, p: u8| {
        let mut v = vec![0x90u8, 1, 0, 0, 0];
        v.extend(k.to_le_bytes());
        v.extend([m, p]);
        Event::decode(&v)
    };
    assert!(key('a' as u32, 0, 1).is_ok());
    assert_eq!(key(0, 0, 1), Err(WireError::BadKey));
    assert_eq!(key(0x7f, 0, 1), Err(WireError::BadKey));
    assert_eq!(key(0xd800, 0, 1), Err(WireError::BadKey));
    assert_eq!(key(0x11_0000, 0, 1).map(|_| ()), Ok(()));
    assert_eq!(key(0x11_000b, 0, 1), Err(WireError::BadKey));
    assert_eq!(key(u32::MAX, 0, 1), Err(WireError::BadKey));
    assert_eq!(key(97, 8, 1), Err(WireError::BadFlag));
    assert_eq!(key(97, 0, 2), Err(WireError::BadFlag));
    assert_eq!(
        Event::decode(&[0x92, 1, 0, 0, 0, 2]),
        Err(WireError::BadFlag)
    );
    assert_eq!(
        Event::decode(&[0x91, 1, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        Err(WireError::BadValue)
    );
    assert_eq!(
        Event::decode(&[0x91, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9]),
        Err(WireError::BadFlag)
    );
    assert_eq!(Reply::decode(&[0x82, 0]), Err(WireError::BadValue));
    assert_eq!(Reply::decode(&[0x82, 9]), Err(WireError::BadValue));
}

#[test]
fn random_bytes_never_panic_and_accepted_ones_re_encode_identically() {
    let mut s = 0x1234_5678_9abc_def0u64;
    let mut b = [0u8; MAX_MSG];
    for _ in 0..200_000 {
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let len = ((s >> 40) % 24) as usize;
        let mut m = Vec::with_capacity(len);
        let mut t = s;
        for i in 0..len {
            t = t
                .wrapping_mul(6364136223846793005)
                .wrapping_add(i as u64 + 1);
            m.push(if i == 0 {
                [
                    1u8, 2, 3, 4, 5, 6, 7, 8, 0x80, 0x81, 0x82, 0x90, 0x91, 0x92, 0x93, 0,
                ][(t >> 50) as usize % 16]
            } else {
                (t >> 56) as u8
            });
        }
        if let Ok(r) = Request::decode(&m) {
            let n = r.encode(&mut b).unwrap();
            assert_eq!(&b[..n], &m[..]);
        }
        if let Ok(e) = Event::decode(&m) {
            let n = e.encode(&mut b).unwrap();
            assert_eq!(&b[..n], &m[..]);
        }
        if let Ok(r) = Reply::decode(&m) {
            let n = r.encode(&mut b).unwrap();
            assert_eq!(&b[..n], &m[..]);
        }
    }
}

#[test]
fn messages_fit_the_message_limit() {
    let mut b = [0u8; MAX_MSG];
    let t = "y".repeat(MAX_TITLE);
    let n = Request::Create {
        w: 1,
        h: 1,
        title: &t,
    }
    .encode(&mut b)
    .unwrap();
    assert!(n <= MAX_MSG);
}
