//! Ferrite kernel. M2: MMU + W^X, frame allocator, heap; plus a visual desktop on ramfb.
#![no_std]
#![no_main]

extern crate alloc;

mod boot;
mod console;
mod desktop;
mod fwcfg;
mod gfx;
mod input;
mod mm;
mod semihosting;
mod trap;

use linked_list_allocator::LockedHeap;

#[global_allocator]
static ALLOC: LockedHeap = LockedHeap::empty();

const W: i32 = 1280;
const H: i32 = 800;

#[unsafe(no_mangle)]
pub extern "C" fn kmain(_dtb: usize) -> ! {
    trap::init();
    println!("Ferrite OS v{} booting", env!("CARGO_PKG_VERSION"));
    println!("  current EL = {}", boot::current_el());
    mm::init();
    selftest();

    #[cfg(feature = "fault-test")]
    {
        println!("fault-test: writing to read-only kernel text...");
        // SAFETY: intentionally violates W^X to verify the MMU raises a permission fault.
        unsafe { (mm::mmu::rodata_start() as *mut u8).write_volatile(0) };
        println!("fault-test: NOT PROTECTED");
    }

    let fb = alloc::vec![0u32; (W * H) as usize];
    if !fwcfg::ramfb_init(fb.as_ptr(), W as u32, H as u32) {
        println!("no ramfb device: headless mode");
        println!("Hello Ferrite");
        semihosting::exit(0)
    }
    println!("display: ramfb {W}x{H}");
    let mut devs = input::init();
    println!("Hello Ferrite");

    let mut canvas = gfx::Canvas::new(W, H);
    let mut desk = desktop::Desktop::new(W, H);
    let mut last_sec = 0;
    loop {
        for d in devs.iter_mut() {
            d.poll(|e| desk.handle(e));
        }
        let sec = desktop::uptime_ms() / 500;
        if sec != last_sec {
            last_sec = sec;
            desk.dirty = true;
        }
        if desk.dirty {
            desk.render(&mut canvas);
            canvas.blit_to(fb.as_ptr() as *mut u32);
        }
        core::hint::spin_loop();
    }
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
