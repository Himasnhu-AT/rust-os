//! Write-ahead metadata journal (OSTEP ch. 42, ordered mode).
//!
//! Journal layout: block 0 is the descriptor (sequence number and target addresses), block 1 the
//! commit record, blocks 2.. the new images of the target blocks. Protocol for one transaction:
//!
//! 1. file data was already written to newly allocated blocks (nothing references them yet);
//! 2. write descriptor and images; **flush** (data and journal are durable);
//! 3. write the commit record; **flush** (the transaction is now committed);
//! 4. checkpoint: write the images to their home locations; **flush**;
//! 5. overwrite the commit record with an idle marker; **flush**.
//!
//! A crash before 3 completes leaves the old state; after it, mount replays step 4. The commit
//! record carries a CRC over the whole transaction so a half-persisted transaction is never replayed
//! as if it were whole.

use crate::crc::Crc32c;
use crate::disk::{
    Layout, MAX_TXN_BLOCKS, PAYLOAD, Payload, get_u32, get_u64, put_u32, put_u64, read_payload,
    write_payload, zero_payload,
};
use crate::{BlockDevice, Error};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

const DESC_MAGIC: u64 = 0x4A52_4E4C_4445_5343; // "JRNLDESC"
const COMMIT_MAGIC: u64 = 0x4A52_4E4C_434F_4D54; // "JRNLCOMT"
const IDLE_MAGIC: u64 = 0x4A52_4E4C_4944_4C45; // "JRNLIDLE"
const DESC_HEADER: usize = 24;
const _: () = assert!(DESC_HEADER + MAX_TXN_BLOCKS * 4 <= PAYLOAD);

/// A committed transaction read back from the journal.
pub(crate) struct Committed {
    pub seq: u64,
    pub blocks: Vec<(u32, Box<Payload>)>,
}

pub(crate) enum State {
    /// No transaction pending; the next one gets sequence `next_seq`.
    Idle { next_seq: u64 },
    /// A fully committed transaction that has not been marked idle: it must be (re)applied.
    Committed(Committed),
}

fn txn_crc(seq: u64, blocks: &[(u32, Box<Payload>)]) -> u32 {
    let mut c = Crc32c::new();
    c.update(&seq.to_le_bytes());
    c.update(&(blocks.len() as u32).to_le_bytes());
    for (target, _) in blocks {
        c.update(&target.to_le_bytes());
    }
    for (_, img) in blocks {
        c.update(&img[..]);
    }
    c.finish()
}

fn marker(magic: u64, seq: u64, count: u32, crc: u32) -> Box<Payload> {
    let mut p = zero_payload();
    put_u64(&mut p[..], 0, magic);
    put_u64(&mut p[..], 8, seq);
    put_u32(&mut p[..], 16, count);
    put_u32(&mut p[..], 20, crc);
    p
}

/// Writes the journal records of an empty journal at `seq` (used by format and by checkpoint end).
pub(crate) fn write_idle<D: BlockDevice>(dev: &mut D, l: &Layout, seq: u64) -> Result<(), Error> {
    write_payload(dev, l.commit_block(), &marker(IDLE_MAGIC, seq, 0, 0))
}

/// Reads the journal state. A commit record that fails its checksum is a torn commit write, i.e. an
/// uncommitted transaction (the old state is intact by construction), not an error.
pub(crate) fn read_state<D: BlockDevice>(dev: &mut D, l: &Layout) -> Result<State, Error> {
    let commit = match read_payload(dev, l.commit_block()) {
        Ok(p) => p,
        Err(Error::Checksum { .. }) => {
            // Torn commit write. Keep sequence numbers moving past whatever descriptor is there.
            let next_seq = match read_payload(dev, l.journal_start) {
                Ok(d) if get_u64(&d[..], 0) == DESC_MAGIC => get_u64(&d[..], 8).saturating_add(1),
                _ => 1,
            };
            return Ok(State::Idle { next_seq });
        }
        Err(e) => return Err(e),
    };
    let seq = get_u64(&commit[..], 8);
    match get_u64(&commit[..], 0) {
        IDLE_MAGIC => Ok(State::Idle {
            next_seq: seq.saturating_add(1),
        }),
        COMMIT_MAGIC => {
            let count = get_u32(&commit[..], 16) as usize;
            let crc = get_u32(&commit[..], 20);
            if count == 0 || count > MAX_TXN_BLOCKS {
                return Err(Error::Corrupt("journal commit record block count"));
            }
            let desc = read_payload(dev, l.journal_start)?;
            if get_u64(&desc[..], 0) != DESC_MAGIC
                || get_u64(&desc[..], 8) != seq
                || get_u32(&desc[..], 16) as usize != count
            {
                return Err(Error::Corrupt(
                    "journal descriptor does not match commit record",
                ));
            }
            let mut blocks = Vec::with_capacity(count);
            for i in 0..count {
                let target = get_u32(&desc[..], DESC_HEADER + i * 4);
                if target < l.bitmap_start || target >= l.total_blocks {
                    return Err(Error::Corrupt(
                        "journal target outside the metadata/data area",
                    ));
                }
                let img = read_payload(dev, l.journal_start + 2 + i as u32)?;
                blocks.push((target, img));
            }
            if txn_crc(seq, &blocks) != crc {
                return Err(Error::Corrupt("journal transaction checksum"));
            }
            Ok(State::Committed(Committed { seq, blocks }))
        }
        _ => Err(Error::Corrupt("journal commit record magic")),
    }
}

/// Steps 2-5 of the protocol for `blocks` (already ordered after the data writes).
pub(crate) fn commit<D: BlockDevice>(
    dev: &mut D,
    l: &Layout,
    seq: u64,
    tx: &BTreeMap<u32, Box<Payload>>,
) -> Result<(), Error> {
    let blocks: Vec<(u32, Box<Payload>)> = tx.iter().map(|(b, p)| (*b, p.clone())).collect();
    let mut desc = zero_payload();
    put_u64(&mut desc[..], 0, DESC_MAGIC);
    put_u64(&mut desc[..], 8, seq);
    put_u32(&mut desc[..], 16, blocks.len() as u32);
    for (i, (target, _)) in blocks.iter().enumerate() {
        put_u32(&mut desc[..], DESC_HEADER + i * 4, *target);
    }
    write_payload(dev, l.journal_start, &desc)?;
    for (i, (_, img)) in blocks.iter().enumerate() {
        write_payload(dev, l.journal_start + 2 + i as u32, img)?;
    }
    dev.flush()?;
    write_payload(
        dev,
        l.commit_block(),
        &marker(
            COMMIT_MAGIC,
            seq,
            blocks.len() as u32,
            txn_crc(seq, &blocks),
        ),
    )?;
    dev.flush()?;
    checkpoint(dev, l, seq, &blocks)
}

/// Steps 4-5: also used by mount to replay a committed transaction.
pub(crate) fn checkpoint<D: BlockDevice>(
    dev: &mut D,
    l: &Layout,
    seq: u64,
    blocks: &[(u32, Box<Payload>)],
) -> Result<(), Error> {
    for (target, img) in blocks {
        write_payload(dev, *target, img)?;
    }
    dev.flush()?;
    write_idle(dev, l, seq)?;
    dev.flush()?;
    Ok(())
}
