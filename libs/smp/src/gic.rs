//! GICv3 helpers: matching a CPU to its redistributor and encoding software-generated interrupts.

/// GICR_TYPER bit 1: the redistributor has virtual-LPI support, so its frame set is four 64 KiB
/// frames instead of two.
const TYPER_VLPIS: u64 = 1 << 1;
/// GICR_TYPER bit 4: last redistributor in the region.
const TYPER_LAST: u64 = 1 << 4;
/// Size of one redistributor (RD frame plus SGI frame).
const RD_STRIDE: usize = 0x2_0000;
/// Size with the extra VLPI frames.
const RD_STRIDE_VLPI: usize = 0x4_0000;

/// The affinity value (Aff3.Aff2.Aff1.Aff0, one byte each) of an MPIDR_EL1 value.
pub fn mpidr_affinity(mpidr: u64) -> u32 {
    let aff3 = (mpidr >> 32) & 0xff;
    let low = mpidr & 0x00ff_ffff;
    ((aff3 as u32) << 24) | low as u32
}

/// The affinity a redistributor reports in GICR_TYPER[63:32].
pub fn typer_affinity(typer: u64) -> u32 {
    (typer >> 32) as u32
}

/// Why no redistributor was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RdError {
    /// The region ended (Last bit) without a redistributor of this affinity.
    NotFound,
    /// More frames than the caller allows were walked without finding it or reaching the Last bit.
    TooManyFrames,
    /// The reader could not supply a GICR_TYPER at this offset (outside the mapped region).
    Unreadable(usize),
}

/// Walks the redistributor region and returns the byte offset of the RD frame of the redistributor
/// whose affinity is `affinity`. `read_typer` returns GICR_TYPER of the frame at a byte offset from
/// the region base, or None when that offset is not readable.
pub fn find_redistributor(
    affinity: u32,
    mut read_typer: impl FnMut(usize) -> Option<u64>,
    max_frames: usize,
) -> Result<usize, RdError> {
    let mut off = 0usize;
    for _ in 0..max_frames {
        let typer = read_typer(off).ok_or(RdError::Unreadable(off))?;
        if typer_affinity(typer) == affinity {
            return Ok(off);
        }
        if typer & TYPER_LAST != 0 {
            return Err(RdError::NotFound);
        }
        off += if typer & TYPER_VLPIS != 0 {
            RD_STRIDE_VLPI
        } else {
            RD_STRIDE
        };
    }
    Err(RdError::TooManyFrames)
}

/// The value to write to ICC_SGI1R_EL1 to raise SGI `intid` (0..=15) on the one CPU with affinity
/// `target` (routing mode: target list, so IRM = 0).
pub fn sgi1r(target: u32, intid: u8) -> u64 {
    assert!(intid < 16, "SGI interrupt ids are 0..=15");
    let aff0 = (target & 0xff) as u64;
    let aff1 = ((target >> 8) & 0xff) as u64;
    let aff2 = ((target >> 16) & 0xff) as u64;
    let aff3 = ((target >> 24) & 0xff) as u64;
    let range = aff0 / 16;
    let list = 1u64 << (aff0 % 16);
    list | (aff1 << 16) | ((intid as u64) << 24) | (aff2 << 32) | (range << 44) | (aff3 << 48)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mpidr_fields() {
        // MPIDR_EL1 has RES1 bit 31 and the MT/U bits in between: they are not part of the affinity
        assert_eq!(mpidr_affinity(0x8000_0003), 3);
        assert_eq!(mpidr_affinity(0x0000_0102), 0x0000_0102);
        assert_eq!(mpidr_affinity(0x81_8002_0301), 0x8102_0301);
    }

    #[test]
    fn mpidr_aff3_is_the_top_byte() {
        assert_eq!(mpidr_affinity(0x05_0000_0000), 0x0500_0000);
        assert_eq!(mpidr_affinity(0x05_0001_0203), 0x0501_0203);
    }

    #[test]
    fn walks_to_the_matching_frame() {
        // three redistributors, the second has VLPI frames; affinities 0, 1, 2
        let frames: [(usize, u64); 3] = [
            (0, 0),
            (RD_STRIDE, 1u64 << 32 | TYPER_VLPIS),
            (RD_STRIDE + RD_STRIDE_VLPI, 2u64 << 32 | TYPER_LAST),
        ];
        let rd = |off: usize| frames.iter().find(|f| f.0 == off).map(|f| f.1);
        assert_eq!(find_redistributor(0, rd, 8), Ok(0));
        assert_eq!(find_redistributor(1, rd, 8), Ok(RD_STRIDE));
        assert_eq!(find_redistributor(2, rd, 8), Ok(RD_STRIDE + RD_STRIDE_VLPI));
        assert_eq!(find_redistributor(3, rd, 8), Err(RdError::NotFound));
    }

    #[test]
    fn walk_is_bounded_and_reports_unreadable_frames() {
        // no Last bit anywhere
        assert_eq!(
            find_redistributor(9, |_| Some(0), 4),
            Err(RdError::TooManyFrames)
        );
        assert_eq!(
            find_redistributor(9, |o| (o == 0).then_some(0), 4),
            Err(RdError::Unreadable(RD_STRIDE))
        );
    }

    #[test]
    fn sgi_encoding() {
        // CPU 3 of cluster 0, SGI 5: list bit 3, INTID 5 in [27:24]
        assert_eq!(sgi1r(3, 5), 1 << 3 | 5 << 24);
        // Aff1 = 2, Aff0 = 1
        assert_eq!(sgi1r(0x0000_0201, 1), 1 << 1 | 2 << 16 | 1 << 24);
        // Aff0 = 17 needs range selector 1 and list bit 1
        assert_eq!(sgi1r(17, 0), 1 << 1 | 1 << 44);
        // Aff3 and Aff2
        assert_eq!(sgi1r(0x0703_0000, 15), 1 | 3 << 32 | 15 << 24 | 7 << 48);
    }

    #[test]
    #[should_panic(expected = "SGI interrupt ids")]
    fn sgi_id_out_of_range() {
        let _ = sgi1r(0, 16);
    }
}
