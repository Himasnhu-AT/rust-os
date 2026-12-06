//! Pointer hit-testing over a z-ordered list of rectangles.

use wm::Rect;

#[derive(Debug, Clone, Copy)]
pub struct HitItem {
    pub id: u32,
    pub rect: Rect,
    /// Visible part limit (a scroll container, say); a point outside it misses the item.
    pub clip: Option<Rect>,
    pub enabled: bool,
}

/// The id of the topmost item under (x, y); later items are on top. A disabled item still hides
/// whatever is below it, but reports no hit.
pub fn hit_test(items: &[HitItem], x: i32, y: i32) -> Option<u32> {
    let it = items.iter().rev().find(|it| {
        it.rect.contains_point(x, y) && it.clip.is_none_or(|c| c.contains_point(x, y))
    })?;
    it.enabled.then_some(it.id)
}
