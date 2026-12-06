//! Feeds arbitrary bytes to the ELF loader parser. The user window matches the kernel's.
#![no_main]
use libfuzzer_sys::fuzz_target;

const USER_LO: u64 = 0x40_0000;
const USER_HI: u64 = 0x8000_0000_0000;

fuzz_target!(|data: &[u8]| {
    if let Ok(elf) = elf::parse(data, USER_LO, USER_HI) {
        // Every accepted segment must honour the invariants the loader relies on.
        for s in elf.segments() {
            assert!(s.vaddr >= USER_LO && s.vaddr + s.mem_size <= USER_HI);
            assert!(s.file.len() as u64 <= s.mem_size);
            assert!(!(s.writable() && s.executable()));
        }
    }
});
