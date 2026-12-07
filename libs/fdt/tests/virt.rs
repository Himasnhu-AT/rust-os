//! Parses a real QEMU virt device tree (aarch64, 512M, 1 cpu).
#[test]
fn parses_qemu_virt() {
    let blob = include_bytes!("virt.dtb");
    let f = fdt::Fdt::parse(blob).expect("parse");
    assert_eq!(f.memory(), Some((0x4000_0000, 0x2000_0000)));
    assert_eq!(f.cpu_count(), 1);
    let mut ids = [u64::MAX; 4];
    assert_eq!(f.cpu_ids(&mut ids), Ok(1));
    assert_eq!(ids[0], 0);
}
