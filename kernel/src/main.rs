//! Ferrite kernel. M3: traps, GICv3 + 100 Hz timer interrupt, wfi idle; plus the desktop and shell.
#![no_std]
#![no_main]

extern crate alloc;

mod boot;
mod console;
mod desktop;
mod display;
mod fwcfg;
mod gfx;
mod gpu;
mod input;
mod ipc;
mod irq;
mod mm;
mod negtest;
mod netdev;
mod power;
mod proc;
mod sched;
mod semihosting;
mod sys;
mod syscall;
mod trap;
mod virtio;
mod virtio_blk;
mod virtio_net;

use core::alloc::{GlobalAlloc, Layout};
use linked_list_allocator::LockedHeap;

/// Heap wrapper that masks IRQs during allocation, so a thread preempted inside the allocator can
/// never leave the lock held while another thread tries to allocate.
pub struct IrqSafeHeap(LockedHeap);

impl IrqSafeHeap {
    const fn empty() -> Self {
        IrqSafeHeap(LockedHeap::empty())
    }
    /// # Safety
    /// Same contract as Heap::init: the region must be unused, valid RAM; call once.
    pub unsafe fn init(&self, base: *mut u8, size: usize) {
        // SAFETY: forwarded contract.
        unsafe { self.0.lock().init(base, size) }
    }
    pub fn used(&self) -> usize {
        sched::without_irq(|| self.0.lock().used())
    }
}

// SAFETY: forwards to LockedHeap (which upholds the GlobalAlloc contract) with IRQs masked.
unsafe impl GlobalAlloc for IrqSafeHeap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let d = sched::irq_save();
        // SAFETY: same contract as the caller's.
        let p = unsafe { self.0.alloc(l) };
        sched::irq_restore(d);
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let d = sched::irq_save();
        // SAFETY: same contract as the caller's.
        unsafe { self.0.dealloc(p, l) };
        sched::irq_restore(d);
    }
}

#[global_allocator]
static ALLOC: IrqSafeHeap = IrqSafeHeap::empty();

#[unsafe(no_mangle)]
pub extern "C" fn kmain(dtb: usize) -> ! {
    mm::mmu::drop_identity(); // first: from here on nothing is mapped below the higher half
    trap::init();
    println!("Ferrite OS v{} booting", env!("CARGO_PKG_VERSION"));
    println!("  current EL = {}", boot::current_el());
    sys::probe_dtb(dtb); // before mm::init: the heap will cover the blob
    mm::init();
    selftest();
    mm::mmu::selftest();
    irq::init();
    sched::init();
    console::init_rx();
    irq::enable();
    irq_selftest();
    sched_selftest();
    mm::kstack::selftest();
    user_selftest();
    negtest::run();
    virtio_blk::selftest();
    netdev::selftest();

    #[cfg(feature = "fault-test")]
    {
        println!("fault-test: writing to read-only kernel text...");
        // SAFETY: intentionally violates W^X to verify the MMU raises a permission fault.
        unsafe { (mm::mmu::rodata_start() as *mut u8).write_volatile(0) };
        println!("fault-test: NOT PROTECTED");
    }

    if sys::login() {
        // the interactive login owns the serial console until the machine is stopped
        proc::spawn_program_args("login-demo", &["--interactive"])
            .unwrap_or_else(|e| panic!("spawn login-demo: {e}"));
        println!("login: started on the console");
    }
    let Some(mut disp) = display::Display::init() else {
        println!("no display device: headless mode");
        println!("Hello Ferrite");
        semihosting::exit(0)
    };
    let mut devs = input::init();
    println!("Hello Ferrite");

    let (lw, lh) = disp.logical();
    let mut canvas = gfx::Canvas::new(
        disp.w as i32,
        disp.h as i32,
        (display::MAX_W * display::MAX_H) as usize,
    );
    let mut desk = desktop::Desktop::new(lw, lh, disp.scale as i32);
    loop {
        for d in devs.iter_mut() {
            d.poll(|e| desk.handle(e));
        }
        if let Some((w, h)) = disp.poll_resize() {
            canvas.resize(disp.w as i32, disp.h as i32);
            desk.resize(w, h, disp.scale as i32);
        }
        desk.tick();
        // repaint only what changed and present just those rectangles
        let damaged = desk.render(&mut canvas);
        if !damaged.is_empty() {
            disp.present(&canvas, &damaged);
        }
        // sleep until the next timer tick (10 ms) or input interrupt
        irq::wait();
    }
}

fn irq_selftest() {
    let start = irq::ticks();
    let t0 = desktop::uptime_ms();
    while irq::ticks() < start + 10 {
        irq::wait();
        if desktop::uptime_ms() > t0 + 2000 {
            panic!("timer interrupts are not firing");
        }
    }
    println!(
        "selftest: timer IRQ OK ({} ticks in {} ms)",
        irq::ticks() - start,
        desktop::uptime_ms() - t0
    );
}

static COUNTERS: [core::sync::atomic::AtomicU64; 3] = [
    core::sync::atomic::AtomicU64::new(0),
    core::sync::atomic::AtomicU64::new(0),
    core::sync::atomic::AtomicU64::new(0),
];

static STOP_SPINNERS: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

extern "C" fn spinner(i: usize) {
    // never yields: only preemption can let the other threads run; ends when told to
    while !STOP_SPINNERS.load(core::sync::atomic::Ordering::Relaxed) {
        COUNTERS[i].fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    }
}

extern "C" fn sleeper(i: usize) {
    for _ in 0..5 {
        COUNTERS[i].fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        sched::sleep_ms(20);
    }
}

fn sched_selftest() {
    use core::sync::atomic::Ordering::Relaxed;
    sched::spawn("spin-a", spinner, 0).expect("spawn");
    sched::spawn("spin-b", spinner, 1).expect("spawn");
    sched::spawn("sleeper", sleeper, 2).expect("spawn");
    let t0 = desktop::uptime_ms();
    while desktop::uptime_ms() < t0 + 3000 {
        irq::wait();
        if COUNTERS[0].load(Relaxed) > 0
            && COUNTERS[1].load(Relaxed) > 0
            && COUNTERS[2].load(Relaxed) >= 5
        {
            break;
        }
    }
    let c: alloc::vec::Vec<u64> = COUNTERS.iter().map(|x| x.load(Relaxed)).collect();
    assert!(
        c[0] > 0 && c[1] > 0 && c[2] >= 5,
        "scheduler did not run all threads: {c:?}"
    );
    STOP_SPINNERS.store(true, Relaxed);
    sched::yield_now();
    println!("selftest: scheduler OK (3 threads preempted; work counters {c:?})");
}

fn user_selftest() {
    use core::sync::atomic::Ordering::Relaxed;
    let frames = mm::frame::free_count();
    for p in ["asm-hello", "badread", "badwrite", "hello", "ptrcheck"] {
        proc::spawn_demo(p).unwrap_or_else(|e| panic!("spawn {p}: {e}"));
    }
    let t0 = desktop::uptime_ms();
    while desktop::uptime_ms() < t0 + 3000
        && (syscall::EXITS_OK.load(Relaxed) < 3 || syscall::USER_FAULTS.load(Relaxed) < 2)
    {
        irq::wait();
    }
    assert_eq!(
        syscall::EXITS_OK.load(Relaxed),
        3,
        "a user program did not exit cleanly"
    );
    assert_eq!(
        syscall::USER_FAULTS.load(Relaxed),
        2,
        "bad programs were not faulted"
    );
    // let the scheduler reap the finished processes, then check their frames were returned
    for _ in 0..5 {
        sched::yield_now();
        irq::wait();
    }
    // init -> echo-server + echo-client: capabilities, rendezvous IPC and shared memory
    proc::spawn_demo("ipc-demo").unwrap_or_else(|e| panic!("spawn ipc-demo: {e}"));
    let t1 = desktop::uptime_ms();
    while desktop::uptime_ms() < t1 + 3000 && syscall::EXITS_OK.load(Relaxed) < 6 {
        irq::wait();
    }
    assert_eq!(
        syscall::EXITS_OK.load(Relaxed),
        6,
        "ipc-demo/echo-server/echo-client did not all succeed"
    );
    for _ in 0..5 {
        sched::yield_now();
        irq::wait();
    }
    ipc_selftest();
    for _ in 0..5 {
        sched::yield_now();
        irq::wait();
    }
    assert_eq!(
        mm::frame::free_count(),
        frames,
        "address space frames leaked"
    );
    assert_eq!(
        ipc::live_objects(),
        (0, 0),
        "endpoints or shared memory leaked"
    );
    println!(
        "selftest: user mode OK (EL0 syscalls, isolation, fault kill, IPC, capabilities, shared memory, no leaks)"
    );
}

/// Waits (bounded) until a thread named name is in the given state.
fn wait_state(name: &str, state: sched::State) -> u32 {
    let t0 = desktop::uptime_ms();
    while desktop::uptime_ms() < t0 + 3000 {
        if let Some((id, ..)) = sched::snapshot()
            .into_iter()
            .find(|(_, n, s, _)| n == name && *s == state)
        {
            return id;
        }
        irq::wait();
    }
    panic!("{name} never reached {state:?}");
}

fn wait_gone(id: u32) {
    let t0 = desktop::uptime_ms();
    while desktop::uptime_ms() < t0 + 3000 {
        if !sched::snapshot().iter().any(|t| t.0 == id) {
            return;
        }
        sched::yield_now();
        irq::wait();
    }
    panic!("thread {id} was not torn down after kill");
}

/// The text login, driven through the console by whoever started QEMU (scripts/ktest.sh feeds the
/// serial input). It reads the console, so it only runs when asked to with `ferrite.login-test=1`.
fn login_selftest() {
    use core::sync::atomic::Ordering::Relaxed;
    if !sys::login_test() {
        println!("selftest: login SKIPPED: boot argument ferrite.login-test=1 not given");
        return;
    }
    let ok0 = syscall::EXITS_OK.load(Relaxed);
    proc::spawn_demo("login-demo").unwrap_or_else(|e| panic!("spawn login-demo: {e}"));
    let t0 = desktop::uptime_ms();
    // installer + login + sh + login-demo exit 0 (authd and vfsd are killed)
    while desktop::uptime_ms() < t0 + 90_000 && syscall::EXITS_OK.load(Relaxed) < ok0 + 4 {
        irq::wait();
    }
    assert_eq!(
        syscall::EXITS_OK.load(Relaxed),
        ok0 + 4,
        "the login scenario did not finish"
    );
    // killed services are reaped by the scheduler a few ticks later: let that finish before the
    // frame accounting at the end of the user-mode selftest
    for _ in 0..20 {
        sched::yield_now();
        irq::wait();
    }
    println!(
        "selftest: login OK (installer, authd, login, sh, console input, credentials at the file service)"
    );
}

/// Stress, capability-table limits, and kills of processes blocked inside IPC.
fn ipc_selftest() {
    use core::sync::atomic::Ordering::Relaxed;
    let ok0 = syscall::EXITS_OK.load(Relaxed);
    for p in [
        "capfill",
        "stress",
        "timeouts",
        "vfs-demo",
        "contest",
        "args-demo",
    ] {
        proc::spawn_demo(p).unwrap_or_else(|e| panic!("spawn {p}: {e}"));
    }
    let t0 = desktop::uptime_ms();
    // capfill (1) + timeouts (1) + stress parent (1) + 4 workers + vfs-demo (1) + 2 vfs clients
    // + contest (1) + args-demo (1) + its 7 argcheck children
    while desktop::uptime_ms() < t0 + 10_000 && syscall::EXITS_OK.load(Relaxed) < ok0 + 19 {
        irq::wait();
    }
    assert_eq!(
        syscall::EXITS_OK.load(Relaxed),
        ok0 + 19,
        "capfill/stress did not all succeed"
    );
    // the shell runs a script from the file service: sh-demo + sh exit with status 0 (vfsd is killed)
    let ok_sh = syscall::EXITS_OK.load(Relaxed);
    proc::spawn_demo("sh-demo").unwrap_or_else(|e| panic!("spawn sh-demo: {e}"));
    let t_sh = desktop::uptime_ms();
    while desktop::uptime_ms() < t_sh + 10_000 && syscall::EXITS_OK.load(Relaxed) < ok_sh + 2 {
        irq::wait();
    }
    assert_eq!(
        syscall::EXITS_OK.load(Relaxed),
        ok_sh + 2,
        "the shell session did not finish"
    );
    login_selftest();
    // headless compositor: renders the wm demo scene into a heap framebuffer and checks its checksum
    let ok_wm = syscall::EXITS_OK.load(Relaxed);
    proc::spawn_demo("wmdemo").unwrap_or_else(|e| panic!("spawn wmdemo: {e}"));
    let t_wm = desktop::uptime_ms();
    while desktop::uptime_ms() < t_wm + 10_000 && syscall::EXITS_OK.load(Relaxed) < ok_wm + 1 {
        irq::wait();
    }
    assert_eq!(
        syscall::EXITS_OK.load(Relaxed),
        ok_wm + 1,
        "wmdemo did not exit with status 0"
    );
    // kill a receiver and a sender (carrying a shared-memory capability) while they are blocked
    for (name, what) in [
        ("blocker-recv", "receiver"),
        ("blocker-send", "sender"),
        ("blocker-console", "console reader"),
    ] {
        let pid = proc::spawn_demo(name).unwrap_or_else(|e| panic!("spawn {name}: {e}"));
        let id = wait_state(name, sched::State::Blocked);
        assert_eq!(id, pid, "wrong thread for {what}");
        assert!(sched::kill(id), "kill refused for blocked {what}");
        wait_gone(id);
    }
    // init supervises crasher (restarted 3 times, then given up), capfill and hello
    proc::spawn_demo("init").unwrap_or_else(|e| panic!("spawn init: {e}"));
    let ok1 = syscall::EXITS_OK.load(Relaxed);
    let t1 = desktop::uptime_ms();
    // init + capfill + hello exit with status 0
    while desktop::uptime_ms() < t1 + 10_000 && syscall::EXITS_OK.load(Relaxed) < ok1 + 3 {
        irq::wait();
    }
    assert_eq!(
        syscall::EXITS_OK.load(Relaxed),
        ok1 + 3,
        "init did not settle its services"
    );
    assert!(!sched::kill(0), "kmain must not be killable");
    println!("selftest: ipc OK (stress, cap table limits, kill while blocked in recv and send)");
}

fn selftest() {
    use mm::frame;
    let before = frame::free_count();
    let a = frame::alloc().expect("alloc");
    let b = frame::alloc_contig(4).expect("alloc4");
    assert!(a != b && a.is_multiple_of(4096));
    frame::free(a);
    for i in 0..4 {
        frame::free(b + i * 4096);
    }
    assert_eq!(before, frame::free_count());
    let v: alloc::vec::Vec<u64> = (0..1000).collect();
    assert_eq!(v.iter().sum::<u64>(), 499500);
    println!("selftest: frame allocator + heap OK");
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("\n*** KERNEL PANIC: {info}");
    semihosting::exit(1)
}
