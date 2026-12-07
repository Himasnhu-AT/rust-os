//! Kernel threads and a round-robin preemptive scheduler (one tick = one time slice).
//!
//! Context switch saves only callee-saved registers (x19-x30 + sp). Preemption happens inside the
//! timer IRQ handler after the interrupt is acknowledged, so a preempted thread simply resumes
//! inside its own handler and returns through the IRQ exit path.
use crate::ipc::{Cap, CapTable};
use crate::mm::{kstack::KStack, mmu, uspace::AddrSpace};
use alloc::{boxed::Box, string::String, sync::Arc, vec::Vec};
use core::arch::{asm, global_asm};
use sandbox::quota::{Charge, Meter, Refused, page_limit};
use spin::Mutex;

global_asm!(
    r#"
    .section .text
    .global switch_to
switch_to:
    sub     sp, sp, #96
    stp     x19, x20, [sp, #0]
    stp     x21, x22, [sp, #16]
    stp     x23, x24, [sp, #32]
    stp     x25, x26, [sp, #48]
    stp     x27, x28, [sp, #64]
    stp     x29, x30, [sp, #80]
    mov     x9, sp
    str     x9, [x0]
    mov     sp, x1
    ldp     x19, x20, [sp, #0]
    ldp     x21, x22, [sp, #16]
    ldp     x23, x24, [sp, #32]
    ldp     x25, x26, [sp, #48]
    ldp     x27, x28, [sp, #64]
    ldp     x29, x30, [sp, #80]
    add     sp, sp, #96
    ret

    .global thread_trampoline
thread_trampoline:
    msr     daifclr, #2
    mov     x0, x20
    blr     x19
    bl      thread_exit
1:  wfe
    b       1b
"#
);

unsafe extern "C" {
    fn switch_to(prev_sp_slot: *mut usize, next_sp: usize);
    fn thread_trampoline();
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Ready,
    Running,
    Sleeping(u64),
    /// Waiting for an IPC partner; only wake()/deliver() make it runnable again.
    Blocked,
    Dead,
}

pub struct Thread {
    pub id: u32,
    pub name: String,
    pub state: State,
    pub ticks: u64,
    sp: usize,
    _stack: Option<KStack>,
    /// Address space of a user process (None for kernel threads).
    pub space: Option<Box<AddrSpace>>,
    ttbr: usize,
    sp_el0: u64,
    pub user_entry: usize,
    pub user_sp: usize,
    /// Address and length of the argument block passed in x0/x1 at entry (0, 0 = none).
    pub user_args: (usize, usize),
    pub kstack_top: usize,
    pub caps: CapTable,
    /// A confined process (the utilities) has no ambient authority over the console and may act on
    /// the processes of the shell that started it; it works only through the capabilities it was given.
    pub confined: bool,
    /// Set by kill(): a user thread exits at its next kernel exit boundary (syscall return or IRQ
    /// return), after its kernel stack has unwound so every Arc and lock it held was released.
    pub killed: bool,
    /// Tick at which a Blocked thread is woken even if nobody woke it (IPC and wait timeouts).
    pub deadline: Option<u64>,
    /// Process that spawned this one (it can collect the exit status with wait()).
    pub parent: Option<u32>,
    pub exit_code: u64,
    pub mailbox: Option<crate::ipc::Msg>,
    /// Class, uid and spawn depth, fixed when the process is created (see the sandbox crate).
    pub ident: sandbox::Identity,
    /// Id of the process that started this job (a system process starts one per unprivileged child);
    /// system processes and kernel threads are their own job.
    pub job: u32,
    /// May create sockets and use the resolver and the interface queries. Inherited by children
    /// (unless the spawner withholds it) and clearable, never regained: a ratchet.
    pub net_ok: bool,
    /// The job's page meter: shared by every process of an unprivileged job, one per system process.
    pub meter: Arc<Meter>,
    /// This process's image and stack, charged to the meter until the thread is reaped.
    pub _image: Option<Charge<Arc<Meter>>>,
}

struct Sched {
    // boxed so each thread's saved-sp slot keeps a stable address across Vec growth
    #[allow(clippy::vec_box)]
    threads: Vec<Box<Thread>>,
    current: usize,
    next_id: u32,
    ready: bool,
    /// Id of the idle thread: runs only when nothing else is Ready, so schedule() always has a target.
    idle: u32,
    /// Exit statuses of finished children that their parent has not collected yet.
    exits: Vec<ExitRec>,
}

struct ExitRec {
    parent: u32,
    child: u32,
    code: u64,
}

/// Cap on uncollected exit records. A parent that never calls wait() loses its oldest record when the
/// cap is hit, so a careless parent cannot grow kernel memory without bound.
const MAX_EXIT_RECORDS: usize = 256;

/// Exit codes the kernel reports for processes it ended itself.
pub const EXIT_KILLED: u64 = 137;
pub const EXIT_FAULT: u64 = 139;

static SCHED: Mutex<Sched> = Mutex::new(Sched {
    threads: Vec::new(),
    current: 0,
    next_id: 1,
    ready: false,
    idle: 0,
    exits: Vec::new(),
});

/// Upper bound on live threads so a spawn loop cannot exhaust kernel memory.
pub const MAX_THREADS: usize = 128;

extern "C" fn idle_main(_: usize) {
    loop {
        crate::irq::wait();
    }
}

/// Masks IRQs and returns the previous DAIF value.
pub fn irq_save() -> u64 {
    let d: u64;
    // SAFETY: reads DAIF and sets the IRQ mask bit; no memory is touched.
    unsafe { asm!("mrs {}, daif", "msr daifset, #2", out(reg) d, options(nomem, nostack)) };
    d
}

/// Restores a DAIF value saved by [irq_save].
pub fn irq_restore(d: u64) {
    // SAFETY: writes DAIF back to a value it previously held.
    unsafe { asm!("msr daif, {}", in(reg) d, options(nomem, nostack)) };
}

/// Runs f with IRQs masked (so it cannot be preempted while holding scheduler or heap locks).
pub fn without_irq<R>(f: impl FnOnce() -> R) -> R {
    let d = irq_save();
    let r = f();
    irq_restore(d);
    r
}

/// Turns the boot flow into thread 0 ("kmain").
pub fn init() {
    without_irq(|| {
        let mut s = SCHED.lock();
        s.threads.push(Box::new(Thread {
            id: 0,
            name: "kmain".into(),
            state: State::Running,
            ticks: 0,
            sp: 0,
            _stack: None,
            space: None,
            ttbr: mmu::empty_root(),
            sp_el0: 0,
            user_entry: 0,
            user_sp: 0,
            user_args: (0, 0),
            kstack_top: 0,
            caps: CapTable::default(),
            confined: false,
            killed: false,
            deadline: None,
            parent: None,
            exit_code: 0,
            mailbox: None,
            ident: sandbox::Identity::KERNEL,
            job: 0,
            net_ok: false,
            meter: Arc::new(Meter::new(page_limit(sandbox::Class::System))),
            _image: None,
        }));
        s.ready = true;
    });
    let idle = spawn("idle", idle_main, 0).expect("spawn idle");
    without_irq(|| SCHED.lock().idle = idle);
}

/// Who asks for a new process.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Origin {
    /// The kernel itself (boot code, self-tests): the child is a system process.
    Kernel,
    /// The calling process, through SYS_SPAWN: the sandbox policy decides class, uid and limits.
    Process,
    /// The calling process, through SYS_SPAWN_USER: like [Origin::Process], but the child runs as
    /// this uid. Only a system process is allowed to ask (the sandbox policy checks).
    ProcessAs(u32),
}

/// Why a process could not be created.
#[derive(Debug, PartialEq, Eq)]
pub enum SpawnFail {
    /// MAX_THREADS threads exist.
    Full,
    /// No frame for the kernel stack.
    NoMemory,
    /// The sandbox policy refused the spawn.
    Denied(sandbox::Deny),
    /// The job's page quota (or the free-frame reserve) refused the process image.
    Quota(Refused),
}

/// Creates a kernel thread running entry(arg). Returns its id.
/// Fails when MAX_THREADS threads exist.
pub fn spawn(name: &str, entry: extern "C" fn(usize), arg: usize) -> Option<u32> {
    spawn_inner(
        name,
        entry,
        arg,
        None,
        UserInit::default(),
        Vec::new(),
        Origin::Kernel,
    )
    .ok()
}

/// Creates a user process: a kernel thread that switches to the address space and drops to EL0.
pub fn spawn_user(
    name: &str,
    space: Box<AddrSpace>,
    init: UserInit,
    caps: Vec<Cap>,
    origin: Origin,
) -> Result<u32, SpawnFail> {
    spawn_inner(
        name,
        crate::proc::user_main,
        0,
        Some(space),
        init,
        caps,
        origin,
    )
}

/// Where and how a user process starts.
#[derive(Default)]
pub struct UserInit {
    pub entry: usize,
    pub sp: usize,
    /// Address and length of the argument block (0, 0 = none).
    pub args: (usize, usize),
    /// Confined processes (the utilities) have no ambient console and act for the shell that started them.
    pub confined: bool,
    /// May the process use the network (socket syscalls)? A deliberate decision at every spawn site:
    /// the default (false) is no network; see `proc::spawn_elf`.
    pub net_ok: bool,
    /// Pages of the image and stack, charged to the job's meter; 0 for kernel threads.
    pub image_pages: usize,
}

fn spawn_inner(
    name: &str,
    entry: extern "C" fn(usize),
    arg: usize,
    space: Option<Box<AddrSpace>>,
    user: UserInit,
    caps: Vec<Cap>,
    origin: Origin,
) -> Result<u32, SpawnFail> {
    let UserInit {
        entry: user_entry,
        sp: user_sp,
        args: user_args,
        confined,
        net_ok,
        image_pages,
    } = user;
    // read before the scheduler lock: a slightly stale count only makes the reserve check conservative
    // or lets one spawn past it; the job limit is exact
    let free_frames = crate::mm::frame::free_count();
    // guard-paged slot; released when the thread is reaped
    let Some(stack) = KStack::alloc() else {
        drop(caps);
        return Err(SpawnFail::NoMemory);
    };
    let top = stack.top();
    let sp = top - 96;
    // SAFETY: sp..sp+96 lies inside the freshly allocated, 16-byte aligned stack; the frame layout
    // matches what switch_to pops (x19=entry, x20=arg, x29=0, x30=trampoline).
    unsafe {
        let f = sp as *mut usize;
        f.write(entry as usize);
        f.add(1).write(arg);
        f.add(10).write(0);
        f.add(11).write(thread_trampoline as *const () as usize);
    }
    without_irq(|| {
        let mut s = SCHED.lock();
        if s.threads.len() >= MAX_THREADS {
            // the stack and address space drop here; the capabilities go back to the caller, who drops
            // them outside the lock (see [crate::pipe])
            return Err((SpawnFail::Full, caps));
        }
        let id = s.next_id;
        let (ident, job, parent, meter) = match origin {
            Origin::Kernel => (
                sandbox::Identity::KERNEL,
                id,
                None,
                Arc::new(Meter::new(page_limit(sandbox::Class::System))),
            ),
            Origin::Process | Origin::ProcessAs(_) => {
                let p = &s.threads[s.current];
                let load = sandbox::Load {
                    total: s.threads.len(),
                    max_total: MAX_THREADS,
                    job_live: s
                        .threads
                        .iter()
                        .filter(|t| t.job == p.job && t.state != State::Dead)
                        .count(),
                };
                let checked = match origin {
                    Origin::ProcessAs(uid) => sandbox::spawn_check_as(&p.ident, name, &load, uid),
                    _ => sandbox::spawn_check(&p.ident, name, &load),
                };
                let ident = match checked {
                    Ok(i) => i,
                    Err(d) => return Err((SpawnFail::Denied(d), caps)),
                };
                // a system program has a meter of its own; a system process starts a fresh unprivileged
                // job (a new meter) for each unprivileged child; the rest of the job shares one meter
                let meter = if ident.class == sandbox::Class::System
                    || p.ident.class == sandbox::Class::System
                {
                    Arc::new(Meter::new(page_limit(ident.class)))
                } else {
                    p.meter.clone()
                };
                // a system process starts a fresh job for each unprivileged child; an unprivileged
                // process's children stay in its job
                let job = if p.ident.class == sandbox::Class::System {
                    id
                } else {
                    p.job
                };
                (ident, job, Some(p.id), meter)
            }
        };
        let image = if image_pages == 0 {
            None
        } else {
            match Charge::new(
                meter.clone(),
                image_pages,
                free_frames,
                ident.class != sandbox::Class::System,
            ) {
                Ok(c) => Some(c),
                Err(r) => return Err((SpawnFail::Quota(r), caps)),
            }
        };
        s.next_id += 1;
        s.threads.push(Box::new(Thread {
            id,
            name: name.into(),
            state: State::Ready,
            ticks: 0,
            sp,
            _stack: Some(stack),
            ttbr: space
                .as_ref()
                .map(|s| s.root())
                .unwrap_or_else(mmu::empty_root),
            space,
            sp_el0: 0,
            user_entry,
            user_sp,
            user_args,
            kstack_top: top,
            caps: {
                let mut t = CapTable::default();
                for c in caps {
                    // the callers check that they fit (at most 8, the table holds 64)
                    assert!(t.insert(c).is_ok(), "spawn: capability table too small");
                }
                t
            },
            confined,
            killed: false,
            deadline: None,
            parent,
            exit_code: 0,
            mailbox: None,
            ident,
            job,
            net_ok,
            meter,
            _image: image,
        }));
        Ok(id)
    })
    // an Err holds the capabilities: dropped here, outside the scheduler lock
    .map_err(|(why, caps)| {
        drop(caps);
        why
    })
}

/// Picks the next runnable thread and switches to it. Must be called with IRQs masked.
fn schedule() {
    let (prev_slot, next_sp) = {
        let mut s = SCHED.lock();
        assert!(s.ready, "scheduler invoked before sched::init");
        let now = crate::irq::ticks();
        for t in s.threads.iter_mut() {
            match t.state {
                State::Sleeping(until) if until <= now => t.state = State::Ready,
                State::Blocked if t.deadline.is_some_and(|d| d <= now) => t.state = State::Ready,
                _ => {}
            }
        }
        // reap finished threads (never the current one: we are running on its stack)
        let mut i = 0;
        while i < s.threads.len() {
            if s.threads[i].state == State::Dead && i != s.current {
                s.threads.remove(i);
                if i < s.current {
                    s.current -= 1;
                }
            } else {
                i += 1;
            }
        }
        let n = s.threads.len();
        let cur = s.current;
        let idle = s.idle;
        // round-robin over real threads; the idle thread is the last resort
        // A killed process goes first: it only has to unwind and exit, which frees its memory, so a
        // kill takes effect within a tick per victim however many other threads are runnable.
        let next = (0..n)
            .find(|&i| s.threads[i].state == State::Ready && s.threads[i].killed)
            .or_else(|| {
                (1..=n)
                    .map(|k| (cur + k) % n)
                    .find(|&i| s.threads[i].state == State::Ready && s.threads[i].id != idle)
            })
            .or_else(|| (s.threads[cur].state == State::Running).then_some(cur))
            .or_else(|| {
                s.threads
                    .iter()
                    .position(|t| t.id == idle && t.state == State::Ready)
            });
        // Every non-idle thread may be blocked, but the idle thread is always Ready or Running, so a
        // target exists; if not, the invariant is broken and continuing would run a blocked thread.
        let next = next.expect("scheduler: no runnable thread (idle thread missing)");
        if next == cur {
            s.threads[cur].state = State::Running;
            return;
        }
        if s.threads[cur].state == State::Running {
            s.threads[cur].state = State::Ready;
        }
        s.threads[next].state = State::Running;
        s.current = next;
        let sp_el0: u64;
        // SAFETY: reads the EL0 stack pointer register of the thread being switched out.
        unsafe { asm!("mrs {}, sp_el0", out(reg) sp_el0, options(nomem, nostack)) };
        s.threads[cur].sp_el0 = sp_el0;
        let (nt, ns) = (s.threads[next].ttbr, s.threads[next].sp_el0);
        if nt != s.threads[cur].ttbr {
            mmu::switch_root(nt);
        }
        // SAFETY: restores the incoming thread's EL0 stack pointer.
        unsafe { asm!("msr sp_el0, {}", in(reg) ns, options(nomem, nostack)) };
        let slot = &mut s.threads[cur].sp as *mut usize;
        (slot, s.threads[next].sp)
    };
    // SAFETY: both stacks stay allocated (a dead thread is only reaped after another thread ran);
    // the lock is released and IRQs are masked, so nothing else touches the saved sp slots.
    unsafe { switch_to(prev_slot, next_sp) };
}

/// Called from the timer IRQ after acknowledging it.
pub fn tick() {
    if let Some(mut s) = SCHED.try_lock() {
        let c = s.current;
        if let Some(t) = s.threads.get_mut(c) {
            t.ticks += 1;
        }
    }
    schedule();
    // A killed user thread is only ever preempted at EL0 (syscalls run with IRQs masked), so this
    // IRQ frame holds no locks or Arcs and the thread can be torn down here.
    if killed_user() {
        exit_current(EXIT_KILLED);
    }
}

/// True if the current thread is a user process that has been killed.
pub fn killed_user() -> bool {
    without_irq(|| {
        let s = SCHED.lock();
        let t = &s.threads[s.current];
        t.killed && t.space.is_some()
    })
}

/// Number of user processes that were killed (or are dead) and still hold their address space.
/// A process releases its memory and capabilities itself when it exits (see thread_exit), so zero
/// means every kill and exit so far has returned its frames, endpoints and shared memory; only the
/// bookkeeping record of a dead thread may remain until the scheduler reaps it.
pub fn pending_teardown() -> usize {
    without_irq(|| {
        SCHED
            .lock()
            .threads
            .iter()
            .filter(|t| t.space.is_some() && (t.killed || t.state == State::Dead))
            .count()
    })
}

/// Gives up the rest of the time slice.
pub fn yield_now() {
    without_irq(schedule);
}

/// Sleeps for at least ms milliseconds (rounded up to ticks).
pub fn sleep_ms(ms: u64) {
    let until = crate::irq::ticks() + ms.div_ceil(1000 / crate::irq::HZ) + 1;
    let d = irq_save();
    {
        let mut s = SCHED.lock();
        let c = s.current;
        s.threads[c].state = State::Sleeping(until);
    }
    schedule();
    irq_restore(d);
}

/// Tick at which a thread last finished (exited or was torn down after a kill); lets the boot test
/// measure how long a kill takes without depending on when it gets the CPU back itself.
pub static LAST_EXIT_TICK: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

#[unsafe(no_mangle)]
extern "C" fn thread_exit() -> ! {
    irq_save();
    LAST_EXIT_TICK.store(crate::irq::ticks(), core::sync::atomic::Ordering::Relaxed);
    // Capabilities and an undelivered message are released here, outside the scheduler lock: dropping
    // the last reference to a pipe end wakes its peer, which takes that lock.
    let (caps, mail) = with_current(|t| (core::mem::take(&mut t.caps), t.mailbox.take()));
    drop((caps, mail));
    // The process's memory is released here, on its own exit, and not when the scheduler later
    // reaps the thread: a finished process holds no frames, endpoints or shared memory from the
    // moment it is Dead, whenever the next schedule() call happens.
    let (space, caps) = {
        let mut s = SCHED.lock();
        let c = s.current;
        s.threads[c].state = State::Dead;
        s.threads[c].ttbr = mmu::empty_root();
        let released = (
            s.threads[c].space.take(),
            core::mem::take(&mut s.threads[c].caps),
        );
        let (me, code, parent) = (s.threads[c].id, s.threads[c].exit_code, s.threads[c].parent);
        // children of a dead process can no longer be collected
        s.exits.retain(|e| e.parent != me);
        if let Some(p) = parent
            && let Some(pt) = s
                .threads
                .iter_mut()
                .find(|t| t.id == p && t.state != State::Dead)
        {
            // a parent blocked anywhere is woken; waiters re-check their condition, so this is safe
            if pt.state == State::Blocked {
                pt.state = State::Ready;
            }
            if s.exits.len() >= MAX_EXIT_RECORDS {
                // drop this parent's oldest record rather than grow without bound
                match s.exits.iter().position(|e| e.parent == p) {
                    Some(i) => {
                        s.exits.remove(i);
                    }
                    None => {
                        s.exits.remove(0);
                    }
                }
            }
            s.exits.push(ExitRec {
                parent: p,
                child: me,
                code,
            });
        }
        released
    };
    // leave the address space before its frames are freed
    mmu::switch_root(mmu::empty_root());
    drop(space);
    drop(caps);
    schedule();
    loop {
        crate::irq::wait();
    }
}

/// Snapshot for ps/top: (id, name, state, cpu ticks).
pub fn snapshot() -> Vec<(u32, String, State, u64)> {
    without_irq(|| {
        SCHED
            .lock()
            .threads
            .iter()
            .map(|t| (t.id, t.name.clone(), t.state, t.ticks))
            .collect()
    })
}

/// Snapshot of the user processes only (not kernel threads, not dead ones) for the ps system call.
pub fn user_snapshot() -> Vec<(u32, String, State, u64)> {
    without_irq(|| {
        SCHED
            .lock()
            .threads
            .iter()
            .filter(|t| t.space.is_some() && t.state != State::Dead)
            .map(|t| (t.id, t.name.clone(), t.state, t.ticks))
            .collect()
    })
}

/// Asks a user process to die. It exits itself at its next kernel exit boundary, after unwinding,
/// so nothing it holds (endpoint locks, capability Arcs) is leaked. Kernel threads cannot be killed:
/// they may be preempted holding a non-IRQ lock, which would then never be released.
pub fn kill(id: u32) -> bool {
    without_irq(|| {
        let mut s = SCHED.lock();
        let cur = s.current;
        match s.threads.iter().position(|t| t.id == id) {
            Some(i) if i != cur && s.threads[i].space.is_some() && !s.threads[i].killed => {
                let t = &mut s.threads[i];
                t.killed = true;
                if matches!(t.state, State::Blocked | State::Sleeping(_)) {
                    t.state = State::Ready;
                }
                true
            }
            _ => false,
        }
    })
}

/// Hands the running thread's id and name to f, for the fatal fault report. Never blocks and never
/// allocates (the fault may have hit inside the scheduler or the heap); false when the scheduler lock
/// is held and the thread cannot be named.
pub fn with_current_ident(f: impl FnOnce(u32, &str)) -> bool {
    let Some(s) = SCHED.try_lock() else {
        return false;
    };
    let Some(t) = s.threads.get(s.current) else {
        return false;
    };
    f(t.id, &t.name);
    true
}

/// Runs f on the current thread's control block (IRQs masked while it runs).
pub fn with_current<R>(f: impl FnOnce(&mut Thread) -> R) -> R {
    without_irq(|| {
        let mut s = SCHED.lock();
        let c = s.current;
        f(&mut s.threads[c])
    })
}

/// Terminates the calling thread/process with an exit status the parent can collect.
pub fn exit_current(code: u64) -> ! {
    with_current(|t| t.exit_code = code);
    thread_exit()
}

/// Kills a process on behalf of `caller`: a process may kill the processes it spawned; a confined
/// process (a utility) acts for the shell that started it, so it may kill that shell's other
/// children, but never the shell and never itself.
pub fn kill_child(caller: u32, child: u32) -> bool {
    let allowed = without_irq(|| {
        let s = SCHED.lock();
        let scope = match s.threads.iter().find(|t| t.id == caller) {
            Some(t) if t.confined => t.parent,
            Some(_) => Some(caller),
            None => None,
        };
        child != caller
            && scope.is_some()
            && s.threads.iter().any(|t| t.id == child && t.parent == scope)
    });
    allowed && kill(child)
}

#[derive(Debug, PartialEq, Eq)]
pub enum WaitError {
    /// The caller has no children left (alive or uncollected).
    NoChild,
    Killed,
    Timeout,
}

/// Blocks until a child of the calling process exits; returns (child id, exit status).
pub fn wait_child(deadline: Option<u64>) -> Result<(u32, u64), WaitError> {
    let d = irq_save();
    let r = loop {
        let mut s = SCHED.lock();
        let c = s.current;
        let me = s.threads[c].id;
        if let Some(i) = s.exits.iter().position(|e| e.parent == me) {
            let e = s.exits.remove(i);
            break Ok((e.child, e.code));
        }
        if !s
            .threads
            .iter()
            .any(|t| t.parent == Some(me) && t.state != State::Dead)
        {
            break Err(WaitError::NoChild);
        }
        if s.threads[c].killed {
            break Err(WaitError::Killed);
        }
        if deadline_passed(deadline) {
            break Err(WaitError::Timeout);
        }
        s.threads[c].state = State::Blocked;
        s.threads[c].deadline = deadline;
        drop(s);
        schedule();
        with_current(|t| t.deadline = None);
    };
    irq_restore(d);
    r
}

/// Marks the calling thread Blocked. Call while holding the lock of the object it waits on (lock
/// order is always object lock, then SCHED), so a wake cannot slip in before the state change.
pub fn set_blocked(deadline: Option<u64>) {
    without_irq(|| {
        let mut s = SCHED.lock();
        let c = s.current;
        s.threads[c].state = State::Blocked;
        s.threads[c].deadline = deadline;
    })
}

/// Gives up the CPU after set_blocked(). Returns when woken, killed, or spuriously: callers must
/// re-check their condition in a loop.
pub fn block() {
    let d = irq_save();
    schedule();
    irq_restore(d);
    with_current(|t| {
        debug_assert!(t.state == State::Running);
        t.deadline = None;
    });
}

/// Tick count at which a timeout of ms milliseconds expires (rounded up, plus one tick of slack).
pub fn deadline_after_ms(ms: u64) -> u64 {
    crate::irq::ticks() + ms.div_ceil(1000 / crate::irq::HZ) + 1
}

pub fn deadline_passed(deadline: Option<u64>) -> bool {
    deadline.is_some_and(|d| crate::irq::ticks() >= d)
}

/// Makes a blocked thread runnable (no effect if it is not blocked).
pub fn wake(id: u32) {
    without_irq(|| {
        let mut s = SCHED.lock();
        if let Some(t) = s.threads.iter_mut().find(|t| t.id == id)
            && t.state == State::Blocked
        {
            t.state = State::Ready;
        }
    })
}

/// Hands a message to a blocked receiver; gives the message back if the receiver is gone.
pub fn deliver(id: u32, msg: crate::ipc::Msg) -> Result<(), crate::ipc::Msg> {
    without_irq(|| {
        let mut s = SCHED.lock();
        match s.threads.iter_mut().find(|t| t.id == id) {
            Some(t) if t.state == State::Blocked => {
                t.mailbox = Some(msg);
                t.state = State::Ready;
                Ok(())
            }
            _ => Err(msg),
        }
    })
}

/// Takes the message delivered to the current thread, if any.
pub fn take_mailbox() -> Option<crate::ipc::Msg> {
    with_current(|t| t.mailbox.take())
}
