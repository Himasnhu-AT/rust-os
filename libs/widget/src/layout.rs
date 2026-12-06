//! Row/column layout with minimum sizes, flexible weights, gaps and padding.
//!
//! All arithmetic is in `u64`/`i64`. The layout area is first clipped to the `i32` coordinate space.
//! When the minimum sizes do not fit, items are placed in order and the ones that run past the end
//! are clipped (down to zero size): the container never overflows and no item leaves it.

use alloc::vec::Vec;
use wm::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// Items side by side, left to right.
    Row,
    /// Items stacked, top to bottom.
    Column,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item {
    /// Smallest main-axis size.
    pub min: u32,
    /// Share of the leftover main-axis space (0 = none).
    pub flex: u32,
}

/// Lays `items` out inside `area` shrunk by `pad` on every side; `gap` separates neighbours.
/// Returns one rectangle per item, in order, each inside the padded area.
pub fn linear(area: Rect, axis: Axis, items: &[Item], gap: u32, pad: u32) -> Vec<Rect> {
    let left = area.left();
    let top = area.top();
    let right = area.right().min(i32::MAX as i64);
    let bottom = area.bottom().min(i32::MAX as i64);
    // Padding larger than the area leaves an empty inner box at the padded origin.
    let max = i32::MAX as i64;
    let (il, it) = ((left + pad as i64).min(max), (top + pad as i64).min(max));
    let (ir, ib) = ((right - pad as i64).max(il), (bottom - pad as i64).max(it));
    let (mstart, mend, cstart, cend) = match axis {
        Axis::Row => (il, ir, it, ib),
        Axis::Column => (it, ib, il, ir),
    };
    let main = (mend - mstart).max(0) as u64;
    let n = items.len() as u64;
    let gaps = n.saturating_sub(1) * gap as u64;
    let fixed: u64 = items.iter().map(|i| i.min as u64).sum();
    let mut sizes: Vec<u64> = items.iter().map(|i| i.min as u64).collect();
    if fixed + gaps < main {
        let free = main - fixed - gaps;
        let total_flex: u64 = items.iter().map(|i| i.flex as u64).sum();
        {
            // With no flexible item total_flex is 0: every share is 0 and nothing is handed out.
            let mut given = 0;
            for (s, it) in sizes.iter_mut().zip(items) {
                let share = (free * it.flex as u64).checked_div(total_flex).unwrap_or(0);
                *s += share;
                given += share;
            }
            // Hand the rounding remainder out one pixel at a time, first flexible items first.
            let mut rest = free - given;
            for (s, it) in sizes.iter_mut().zip(items) {
                if rest == 0 {
                    break;
                }
                if it.flex > 0 {
                    *s += 1;
                    rest -= 1;
                }
            }
        }
    }
    let mut pos = mstart;
    let mut out = Vec::with_capacity(items.len());
    for s in sizes {
        let start = pos;
        let end = (start + s as i64).min(mend);
        let r = match axis {
            Axis::Row => (start, cstart, end, cend),
            Axis::Column => (cstart, start, cend, end),
        };
        // Edges lie inside the clipped area, so only emptiness can make this fail.
        out.push(
            Rect::from_edges(r.0, r.1, r.2, r.3).unwrap_or(Rect::new(r.0 as i32, r.1 as i32, 0, 0)),
        );
        pos = (end + gap as i64).min(mend);
    }
    out
}
