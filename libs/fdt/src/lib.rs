//! Minimal flattened device tree (DTB) reader. Bounds-checked, no unsafe, no allocation.
#![no_std]
#![forbid(unsafe_code)]

const MAGIC: u32 = 0xd00d_feed;
const BEGIN_NODE: u32 = 1;
const END_NODE: u32 = 2;
const PROP: u32 = 3;
const NOP: u32 = 4;
const END: u32 = 9;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    BadMagic,
    Truncated,
    Malformed,
}

#[derive(Clone, Copy)]
pub struct Fdt<'a> {
    data: &'a [u8],
    structs: usize,
    strings: usize,
    struct_len: usize,
    strings_len: usize,
}

fn be32(d: &[u8], off: usize) -> Result<u32, Error> {
    let b = d.get(off..off + 4).ok_or(Error::Truncated)?;
    Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Reads a big-endian value of 4 or 8 bytes (device tree cells).
fn cells(b: &[u8]) -> u64 {
    b.iter().fold(0u64, |a, &x| (a << 8) | x as u64)
}

/// A property seen while walking the tree.
pub struct Prop<'a> {
    /// Names of the enclosing nodes, from the root down (root = "").
    pub path: [&'a str; 8],
    pub depth: usize,
    pub name: &'a str,
    pub value: &'a [u8],
}

impl<'a> Prop<'a> {
    pub fn node(&self) -> &'a str {
        self.path[self.depth.saturating_sub(1).min(7)]
    }
}

impl<'a> Fdt<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Fdt<'a>, Error> {
        if be32(data, 0)? != MAGIC {
            return Err(Error::BadMagic);
        }
        let total = (be32(data, 4)? as usize).min(data.len());
        let data = &data[..total];
        let (so, sto) = (be32(data, 8)? as usize, be32(data, 12)? as usize);
        let (stsz, ssz) = (be32(data, 32)? as usize, be32(data, 36)? as usize);
        if so.checked_add(ssz).is_none_or(|e| e > total)
            || sto.checked_add(stsz).is_none_or(|e| e > total)
        {
            return Err(Error::Truncated);
        }
        Ok(Fdt {
            data,
            structs: so,
            strings: sto,
            struct_len: ssz,
            strings_len: stsz,
        })
    }

    /// Total size recorded in the header.
    pub fn total_size(&self) -> usize {
        self.data.len()
    }

    fn cstr(&self, start: usize, limit: usize) -> Result<(&'a str, usize), Error> {
        let rest = self.data.get(start..limit).ok_or(Error::Truncated)?;
        let n = rest.iter().position(|&b| b == 0).ok_or(Error::Malformed)?;
        let s = core::str::from_utf8(&rest[..n]).map_err(|_| Error::Malformed)?;
        Ok((s, n + 1))
    }

    /// Calls f for every property in the tree, in order.
    pub fn walk(&self, mut f: impl FnMut(&Prop<'a>)) -> Result<(), Error> {
        let end = self.structs + self.struct_len;
        let mut off = self.structs;
        let mut path = [""; 8];
        let mut depth = 0usize;
        loop {
            let tag = be32(self.data, off)?;
            off += 4;
            if off > end {
                return Err(Error::Truncated);
            }
            match tag {
                BEGIN_NODE => {
                    let (name, n) = self.cstr(off, end)?;
                    off = (off + n + 3) & !3;
                    if depth < 8 {
                        path[depth] = name;
                    }
                    depth += 1;
                }
                END_NODE => {
                    depth = depth.checked_sub(1).ok_or(Error::Malformed)?;
                }
                PROP => {
                    let len = be32(self.data, off)? as usize;
                    let nameoff = be32(self.data, off + 4)? as usize;
                    off += 8;
                    let value = self
                        .data
                        .get(off..off.checked_add(len).ok_or(Error::Malformed)?)
                        .ok_or(Error::Truncated)?;
                    off = (off + len + 3) & !3;
                    if nameoff >= self.strings_len {
                        return Err(Error::Malformed);
                    }
                    let (name, _) =
                        self.cstr(self.strings + nameoff, self.strings + self.strings_len)?;
                    f(&Prop {
                        path,
                        depth,
                        name,
                        value,
                    });
                }
                NOP => {}
                END => return Ok(()),
                _ => return Err(Error::Malformed),
            }
        }
    }

    /// First "memory" node region as (base, size), assuming 2 address cells and 2 size cells
    /// (what QEMU virt uses) or 1+1.
    pub fn memory(&self) -> Option<(u64, u64)> {
        let mut out = None;
        let _ = self.walk(|p| {
            if out.is_none() && p.name == "reg" && p.node().starts_with("memory") {
                out = match p.value.len() {
                    16 => Some((cells(&p.value[..8]), cells(&p.value[8..16]))),
                    8 => Some((cells(&p.value[..4]), cells(&p.value[4..8]))),
                    _ => None,
                };
            }
        });
        out
    }

    /// Number of "cpu@N" nodes.
    pub fn cpu_count(&self) -> usize {
        let mut n = 0;
        let _ = self.walk(|p| {
            if p.name == "device_type" && p.value.starts_with(b"cpu\0") {
                n += 1;
            }
        });
        n
    }

    /// Value of a string property (e.g. /chosen bootargs or /model).
    pub fn string(&self, node_prefix: &str, name: &str) -> Option<&'a str> {
        let mut out = None;
        let _ = self.walk(|p| {
            if out.is_none() && p.name == name && p.node().starts_with(node_prefix) {
                out = core::str::from_utf8(p.value)
                    .ok()
                    .map(|s| s.trim_end_matches('\0'));
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    fn build() -> Vec<u8> {
        let strings = b"reg\0device_type\0model\0";
        let mut st: Vec<u8> = Vec::new();
        let node = |st: &mut Vec<u8>, name: &str| {
            st.extend(BEGIN_NODE.to_be_bytes());
            st.extend(name.as_bytes());
            st.push(0);
            while !st.len().is_multiple_of(4) {
                st.push(0);
            }
        };
        let prop = |st: &mut Vec<u8>, nameoff: u32, v: &[u8]| {
            st.extend(PROP.to_be_bytes());
            st.extend((v.len() as u32).to_be_bytes());
            st.extend(nameoff.to_be_bytes());
            st.extend(v);
            while !st.len().is_multiple_of(4) {
                st.push(0);
            }
        };
        node(&mut st, "");
        prop(&mut st, 16, b"test-board\0");
        node(&mut st, "memory@40000000");
        let mut reg = Vec::new();
        reg.extend(0x4000_0000u64.to_be_bytes());
        reg.extend(0x2000_0000u64.to_be_bytes());
        prop(&mut st, 0, &reg);
        st.extend(END_NODE.to_be_bytes());
        node(&mut st, "cpus");
        node(&mut st, "cpu@0");
        prop(&mut st, 4, b"cpu\0");
        st.extend(END_NODE.to_be_bytes());
        st.extend(END_NODE.to_be_bytes());
        st.extend(END_NODE.to_be_bytes());
        st.extend(END.to_be_bytes());
        let off_struct = 40u32;
        let off_str = off_struct + st.len() as u32;
        let total = off_str + strings.len() as u32;
        let mut h = Vec::new();
        for v in [
            MAGIC,
            total,
            off_struct,
            off_str,
            0,
            17,
            16,
            0,
            strings.len() as u32,
            st.len() as u32,
        ] {
            h.extend(v.to_be_bytes());
        }
        h.extend(&st);
        h.extend(strings);
        h
    }

    #[test]
    fn reads_memory_cpus_model() {
        let b = build();
        let f = Fdt::parse(&b).unwrap();
        assert_eq!(f.memory(), Some((0x4000_0000, 0x2000_0000)));
        assert_eq!(f.cpu_count(), 1);
        assert_eq!(f.string("", "model"), Some("test-board"));
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(Fdt::parse(&[0; 64]).err(), Some(Error::BadMagic));
        assert_eq!(Fdt::parse(&[0xd0, 0x0d]).err(), Some(Error::Truncated));
        let mut b = build();
        b.truncate(60);
        assert!(Fdt::parse(&b).is_err());
        // corrupt tags must not panic
        let mut b = build();
        for i in 40..b.len() {
            let old = b[i];
            b[i] = 0xff;
            if let Ok(f) = Fdt::parse(&b) {
                let _ = f.memory();
                let _ = f.cpu_count();
            }
            b[i] = old;
        }
    }
}
