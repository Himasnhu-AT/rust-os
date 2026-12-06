//! Kernel glue for the network stack: owns the NIC and the `net::Stack`, pumps frames between
//! them, and exposes ping and interface information to the syscall layer.
//!
//! One lock (`NET`) guards both; it is always taken with interrupts masked (see `with_net`) because
//! the holder may otherwise be preempted by a thread that then spins on it with interrupts masked
//! inside a syscall. Nothing blocks or yields while holding it.
use crate::desktop::uptime_ms;
use crate::sched;
use crate::virtio_net::{InitError, Nic, NicError};
use alloc::boxed::Box;
use core::fmt;
use net::{Error, Ipv4, Stack, eth, stack::PingOk};
use spin::Mutex;

pub const ENODEV: i64 = -19;
pub const ENETDOWN: i64 = -100;
pub const EHOSTUNREACH: i64 = -113;
pub const EBUSY: i64 = -16;
pub const EINVAL: i64 = -22;
pub const EIO: i64 = -5;
pub const ETIMEDOUT: i64 = -110;
pub const EINTR: i64 = -4;
/// Size of the buffer SYS_NET_INFO fills: ip, mask, gateway, dns (4 bytes each), mac (6), 2 zero.
pub const INFO_LEN: usize = 24;

pub struct Ip(pub Ipv4);
impl fmt::Display for Ip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}.{}", self.0[0], self.0[1], self.0[2], self.0[3])
    }
}
struct Mac([u8; 6]);
impl fmt::Display for Mac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let m = &self.0;
        write!(
            f,
            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            m[0], m[1], m[2], m[3], m[4], m[5]
        )
    }
}

struct Net {
    nic: Nic,
    stack: Box<Stack>,
    rx: Box<[u8; eth::MAX_FRAME]>,
    ping_done: Option<(u16, Result<PingOk, Error>)>,
    dns_done: Option<Result<net::dns::Answer, Error>>,
    bad_rx: u32,
    tx_errors: u32,
}

static NET: Mutex<Option<Net>> = Mutex::new(None);

fn with_net<R>(f: impl FnOnce(&mut Option<Net>) -> R) -> R {
    let d = sched::irq_save();
    let r = f(&mut NET.lock());
    sched::irq_restore(d);
    r
}

impl Net {
    /// Moves every pending received frame into the stack, runs its timers, sends what it produced
    /// and records the events.
    fn pump(&mut self) {
        let now = uptime_ms();
        // bounded per call so a flood cannot keep the lock for ever
        for _ in 0..64 {
            match self.nic.recv_into(&mut self.rx) {
                Ok(Some(n)) => {
                    let Net {
                        nic,
                        stack,
                        rx,
                        tx_errors,
                        ..
                    } = &mut *self;
                    stack.rx(now, &rx[..n], &mut |f| {
                        if nic.send(f).is_err() {
                            *tx_errors += 1;
                        }
                    });
                }
                Ok(None) => break,
                Err(NicError::BadFrame(_)) => self.bad_rx += 1,
                Err(_) => break, // device broken: nothing more can be received
            }
        }
        let Net {
            nic,
            stack,
            tx_errors,
            ..
        } = &mut *self;
        stack.poll(now, &mut |f| {
            if nic.send(f).is_err() {
                *tx_errors += 1;
            }
        });
        while let Some(e) = self.stack.take_event() {
            match e {
                net::Event::Lease(l) => crate::println!(
                    "net: DHCP lease {} mask {} gateway {} dns {} server {} ({} s)",
                    Ip(l.ip),
                    Ip(l.mask),
                    l.router
                        .map_or_else(|| "none".into(), |r| alloc::format!("{}", Ip(r))),
                    l.dns
                        .map_or_else(|| "none".into(), |r| alloc::format!("{}", Ip(r))),
                    Ip(l.server),
                    l.lease_s
                ),
                net::Event::LeaseLost => crate::println!("net: DHCP lease lost"),
                net::Event::DhcpFailed => {
                    crate::println!("net: DHCP failed: no usable answer from any server")
                }
                net::Event::Ping { seq, result } => self.ping_done = Some((seq, result)),
                net::Event::Dns(r) => self.dns_done = Some(r),
            }
        }
    }
}

/// Brings the NIC up and starts the stack (DHCP begins on the first pump).
pub fn init() -> Result<(), InitError> {
    let nic = Nic::init()?;
    let mac = nic.mac();
    let seed = (uptime_ms() as u32) ^ u32::from_le_bytes([mac[2], mac[3], mac[4], mac[5]]);
    let n = Net {
        nic,
        stack: Box::new(Stack::new(mac, seed)),
        rx: Box::new([0; eth::MAX_FRAME]),
        ping_done: None,
        dns_done: None,
        bad_rx: 0,
        tx_errors: 0,
    };
    crate::println!("net: virtio-net up, mac {}", Mac(mac));
    with_net(|g| *g = Some(n));
    Ok(())
}

fn pump() -> bool {
    with_net(|g| match g {
        Some(n) => {
            n.pump();
            true
        }
        None => false,
    })
}

/// What SYS_NET_INFO reports.
pub struct Info {
    pub ip: Ipv4,
    pub mask: Ipv4,
    pub gateway: Option<Ipv4>,
    pub dns: Option<Ipv4>,
    pub mac: [u8; 6],
}

impl Info {
    pub fn encode(&self) -> [u8; INFO_LEN] {
        let mut b = [0u8; INFO_LEN];
        b[0..4].copy_from_slice(&self.ip);
        b[4..8].copy_from_slice(&self.mask);
        b[8..12].copy_from_slice(&self.gateway.unwrap_or([0; 4]));
        b[12..16].copy_from_slice(&self.dns.unwrap_or([0; 4]));
        b[16..22].copy_from_slice(&self.mac);
        b
    }
}

/// Interface state: `ENODEV` without a NIC, `ENETDOWN` while there is no lease.
pub fn info() -> Result<Info, i64> {
    with_net(|g| {
        let n = g.as_ref().ok_or(ENODEV)?;
        if !n.stack.configured() {
            return Err(ENETDOWN);
        }
        Ok(Info {
            ip: n.stack.ip(),
            mask: n.stack.mask(),
            gateway: n.stack.gateway(),
            dns: n.stack.dns_server(),
            mac: n.stack.mac(),
        })
    })
}

fn errno(e: Error) -> i64 {
    match e {
        Error::Timeout => ETIMEDOUT,
        Error::ArpFailed | Error::NoRoute => EHOSTUNREACH,
        Error::NotConfigured => ENETDOWN,
        Error::Busy => EBUSY,
        Error::BadAddress | Error::BadName | Error::BadLength => EINVAL,
        _ => EIO,
    }
}

/// Sends one echo request and waits for the outcome: the round-trip time in milliseconds, or a
/// negative errno. Spins with `yield_now` between pumps so the measured time is not rounded up to
/// scheduler ticks; gives up with EINTR if the calling process is killed meanwhile.
pub fn ping(ip: Ipv4, timeout_ms: u64) -> Result<u64, i64> {
    let seq = with_net(|g| {
        let n = g.as_mut().ok_or(ENODEV)?;
        n.stack.ping(uptime_ms(), ip, timeout_ms).map_err(errno)
    })?;
    loop {
        let done = with_net(|g| {
            let n = g.as_mut()?;
            n.pump();
            match n.ping_done {
                Some((s, r)) if s == seq => {
                    n.ping_done = None;
                    Some(r)
                }
                _ => None,
            }
        });
        if let Some(r) = done {
            return r.map(|ok| ok.rtt_ms).map_err(errno);
        }
        if sched::killed_user() {
            return Err(EINTR);
        }
        sched::yield_now();
    }
}

/// Resolves a name (kernel self-test only): waits at most `cap_ms`.
fn resolve(name: &str, cap_ms: u64) -> Result<net::dns::Answer, Error> {
    with_net(|g| match g {
        Some(n) => n.stack.resolve(uptime_ms(), name),
        None => Err(Error::NotConfigured),
    })?;
    let end = uptime_ms() + cap_ms;
    loop {
        let r = with_net(|g| {
            let n = g.as_mut()?;
            n.pump();
            n.dns_done.take()
        });
        if let Some(r) = r {
            return r;
        }
        if uptime_ms() >= end {
            with_net(|g| {
                if let Some(n) = g {
                    n.stack.cancel_resolve();
                }
            });
            return Err(Error::Timeout);
        }
        crate::irq::wait();
    }
}

/// Background thread: answers ARP and echo requests, renews the lease, expires cache entries.
extern "C" fn netd(_: usize) {
    loop {
        pump();
        sched::sleep_ms(10);
    }
}

/// Boot self-test: DHCP, ARP, ICMP echo to the gateway, a DNS query (informational) and the
/// EL0 `ping` tool. Prints SKIPPED, not OK, when no NIC is attached; ktest accepts that only with
/// KTEST_NO_NET=1.
pub fn selftest() {
    match init() {
        Ok(()) => {}
        Err(InitError::NoDevice) => {
            crate::println!(
                "selftest: virtio-net SKIPPED: no virtio-net device attached (use -device virtio-net-device)"
            );
            return;
        }
        Err(e) => panic!("virtio-net: device present but init failed: {e:?}"),
    }
    let t0 = uptime_ms();
    while uptime_ms() < t0 + 10_000 && info().is_err() {
        pump();
        crate::irq::wait();
    }
    let i = info().unwrap_or_else(|e| panic!("virtio-net: no DHCP lease after 10 s (errno {e})"));
    let gw = i.gateway.expect("DHCP lease without a gateway");
    crate::println!(
        "selftest: net DHCP OK (ip {} mask {} gateway {} dns {} mac {})",
        Ip(i.ip),
        Ip(i.mask),
        Ip(gw),
        i.dns
            .map_or_else(|| "none".into(), |d| alloc::format!("{}", Ip(d))),
        Mac(i.mac)
    );
    let rtt =
        ping(gw, 2000).unwrap_or_else(|e| panic!("virtio-net: ping {} failed (errno {e})", Ip(gw)));
    crate::println!(
        "selftest: net ICMP OK (kernel ping {} replied in {rtt} ms)",
        Ip(gw)
    );
    // a bad request must be refused, not sent
    assert_eq!(ping([0; 4], 100), Err(EINVAL));
    // DNS goes to the host's resolver through QEMU: the answer depends on the host, so it is reported, not asserted
    match resolve("example.com", 4000) {
        Ok(a) => crate::println!(
            "selftest: net DNS answered example.com = {} (ttl {} s)",
            Ip(a.addr),
            a.ttl
        ),
        Err(e) => {
            crate::println!("selftest: net DNS no address for example.com: {e:?} (host resolver)")
        }
    }
    sched::spawn("netd", netd, 0).expect("spawn netd");
    // the EL0 ping tool, through the syscalls
    let ok = crate::syscall::EXITS_OK.load(core::sync::atomic::Ordering::Relaxed);
    crate::proc::spawn_demo("ping").unwrap_or_else(|e| panic!("spawn ping: {e}"));
    let t1 = uptime_ms();
    while uptime_ms() < t1 + 15_000
        && crate::syscall::EXITS_OK.load(core::sync::atomic::Ordering::Relaxed) == ok
    {
        crate::irq::wait();
    }
    assert_eq!(
        crate::syscall::EXITS_OK.load(core::sync::atomic::Ordering::Relaxed),
        ok + 1,
        "the ping tool did not succeed"
    );
    crate::println!("selftest: virtio-net OK (DHCP, ARP, ICMP echo from kernel and EL0)");
}
