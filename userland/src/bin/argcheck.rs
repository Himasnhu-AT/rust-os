#![no_std]
#![no_main]

use userland::*;

/// Started by args-demo with arguments; the first argument names the case and fixes what the whole
/// list must be. Exits 0 only if the arguments arrive exactly as sent. Prints each argument in
/// brackets so the boot test can compare the console output too.
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start(ptr: usize, len: usize) -> ! {
    let Ok(a) = args(ptr, len) else {
        print("argcheck: undecodable arguments\n");
        exit(2)
    };
    print("argcheck:");
    for s in a.iter() {
        print(" [");
        print(s);
        print("]");
    }
    print("\n");
    let sixteen = [
        "sixteen", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
    ];
    let want: &[&str] = match a.get(0) {
        None => &[],
        Some("one") => &["one"],
        Some("empty-arg") => &["empty-arg", "", "x", ""],
        Some("sixteen") => &sixteen,
        Some("utf8") => &["utf8", "h\u{e9}llo", "\u{65e5}\u{672c}"],
        // the longest argument that fits: 255 bytes plus its terminator
        Some(s) if s.len() == spawnargs::MAX_BYTES - 1 && s.bytes().all(|b| b == b'm') => {
            exit(if a.len() == 1 { 0 } else { 1 })
        }
        Some(_) => {
            print("argcheck: unknown case\n");
            exit(3)
        }
    };
    let same = a.len() == want.len() && want.iter().enumerate().all(|(i, w)| a.get(i) == Some(*w));
    exit(if same { 0 } else { 1 })
}
