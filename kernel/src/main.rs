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
mod irq;
mod mm;
mod semihosting;
mod sys;
mod trap;
mod virtio;

use linked_list_allocator::LockedHeap;

#[global_allocator]
static ALLOC: LockedHeap = LockedHeap::empty();

#[unsafe(no_mangle)]
pub extern "C" fn kmain(_dtb: usize) -> ! {
    trap::init();
    println!("Ferrite OS v{} booting", env!("CARGO_PKG_VERSION"));
    println!("  current EL = {}", boot::current_el());
    mm::init();
    selftest();
    irq::init();
    irq::enable();
    irq_selftest();

    #[cfg(feature = "fault-test")]
    {
        println!("fault-test: writing to read-only kernel text...");
        // SAFETY: intentionally violates W^X to verify the MMU raises a permission fault.
        unsafe { (mm::mmu::rodata_start() as *mut u8).write_volatile(0) };
        println!("fault-test: NOT PROTECTED");
    }

    let Some(mut disp) = display::Display::init() else {
        println!("no display device: headless mode");
        println!("Hello Ferrite");
        semihosting::exit(0)
    };
    let mut devs = input::init();
    println!("Hello Ferrite");

    let (lw, lh) = disp.logical();
    let mut canvas = gfx::Canvas::new(lw, lh, (display::MAX_W * display::MAX_H) as usize);
    let mut desk = desktop::Desktop::new(lw, lh, disp.scale as i32);
    let mut last_sec = 0;
    loop {
        for d in devs.iter_mut() {
            d.poll(|e| desk.handle(e));
        }
        if let Some((w, h)) = disp.poll_resize() {
            canvas.resize(w, h);
            desk.resize(w, h, disp.scale as i32);
        }
        let sec = desktop::uptime_ms() / 500;
        if sec != last_sec {
            last_sec = sec;
            desk.dirty = true;
        }
        if desk.dirty {
            desk.render(&mut canvas);
            disp.present(&canvas);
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
