//! Feeds arbitrary bytes to the device tree reader and exercises every accessor on accepted input.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(f) = fdt::Fdt::parse(data) {
        let _ = f.total_size();
        let _ = f.walk(|_| {});
        let _ = f.memory();
        let _ = f.cpu_count();
        let _ = f.string("/chosen", "bootargs");
    }
});
