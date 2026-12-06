#![no_std]
#![no_main]

use net::http::{Body, BodyError, Head, Host, MAX_HEAD, Url};
use userland::*;

/// wget: fetches one http:// URL (no TLS, no redirects followed) and reports what arrived.
///   wget [-p] URL      -p also prints the body
/// Prints "wget: HTTP <status>, <n> bytes, crc32 <hex>". Exit 0 for a complete 2xx response, 1 for
/// anything else (a redirect shows its Location), 2 for bad usage.
const TIMEOUT_MS: u64 = 15_000;

fn usage() -> ! {
    print("usage: wget [-p] http://HOST[:PORT]/PATH\n");
    exit(2)
}

fn fail(what: &str, code: i64) -> ! {
    uprintln!("wget: {what} (error {code})");
    exit(1)
}

fn crc32(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    crc
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start(ptr: usize, len: usize) -> ! {
    let Ok(a) = args(ptr, len) else { usage() };
    let (show, url) = match (a.get(0), a.get(1), a.len()) {
        (Some("-p"), Some(u), 2) => (true, u),
        (Some(u), None, 1) => (false, u),
        _ => usage(),
    };
    let url = match Url::parse(url) {
        Ok(u) => u,
        Err(e) => {
            uprintln!("wget: bad URL: {e:?}");
            exit(2)
        }
    };
    let ip = match url.host {
        Host::Addr(ip) => ip,
        Host::Name(n) => match net_resolve(n, TIMEOUT_MS) {
            Ok(ip) => ip,
            Err(e) => fail("name lookup failed", e),
        },
    };
    let h = net_socket();
    if h < 0 {
        fail("socket", h);
    }
    let h = h as u64;
    let r = sock_connect(h, ip, url.port, TIMEOUT_MS);
    if r < 0 {
        fail("connect failed", r);
    }
    let mut req = [0u8; 1400];
    let Some(n) = url.request("ferrite-wget", &mut req) else {
        print("wget: request too long\n");
        exit(2)
    };
    let r = sock_send_all(h, &req[..n], TIMEOUT_MS);
    if r < 0 {
        fail("send failed", r);
    }
    // the response head
    let mut head = [0u8; MAX_HEAD];
    let mut filled = 0;
    let hd = loop {
        let n = sock_recv(h, &mut head[filled..], TIMEOUT_MS);
        if n < 0 {
            fail("receive failed", n);
        }
        if n == 0 {
            print("wget: connection closed before the response head ended\n");
            exit(1)
        }
        filled += n as usize;
        match Head::parse(&head[..filled]) {
            Ok(Some(hd)) => break hd,
            Ok(None) => {}
            Err(e) => {
                uprintln!("wget: bad response: {e:?}");
                exit(1)
            }
        }
    };
    if let Some((a, b)) = hd.location
        && let Ok(l) = core::str::from_utf8(&head[a..b])
    {
        uprintln!("wget: Location: {l}");
    }
    let mut body = Body::new(&hd);
    let mut crc = !0u32;
    let mut done = false;
    let account = |chunk: &[u8], body: &mut Body, crc: &mut u32| -> bool {
        if show {
            write(1, chunk);
        }
        *crc = crc32(*crc, chunk);
        match body.feed(chunk.len()) {
            Ok(d) => d,
            Err(BodyError::TooMuch) => {
                print("wget: the server sent more than its Content-Length\n");
                exit(1)
            }
            Err(BodyError::Truncated) => exit(1),
        }
    };
    if filled > hd.len {
        done = account(&head[hd.len..filled], &mut body, &mut crc);
    }
    let mut buf = [0u8; 4096];
    while !done {
        let n = sock_recv(h, &mut buf, TIMEOUT_MS);
        if n < 0 {
            fail("receive failed", n);
        }
        if n == 0 {
            break;
        }
        done = account(&buf[..n as usize], &mut body, &mut crc);
    }
    if body.finish().is_err() {
        uprintln!(
            "wget: connection closed after {} bytes: the body is incomplete",
            body.received
        );
        exit(1)
    }
    uprintln!(
        "wget: HTTP {}, {} bytes, crc32 {:08x}",
        hd.status,
        body.received,
        !crc
    );
    exit(if (200..300).contains(&hd.status) {
        0
    } else {
        1
    })
}
