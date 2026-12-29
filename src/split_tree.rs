use eframe::egui::Rect;

pub type PaneId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitDirection {
    /// Side-by-side (left | right)
    Horizontal,
    /// Stacked (top / bottom)
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavDirection {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Debug, Clone)]
pub enum SplitNode {
    Leaf(PaneId),
    Split {
        id: u64,
        direction: SplitDirection,
        ratio: f32,
        first: Box<SplitNode>,
        second: Box<SplitNode>,
    },
}

impl SplitNode {
    pub fn leaf(pane_id: PaneId) -> Self {
        Self::Leaf(pane_id)
    }

    pub fn leaf_count(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Split { first, second, .. } => first.leaf_count() + second.leaf_count(),
        }
    }

    /// Collapses the entire split tree into a single leaf `target`, returning all removed pane IDs.
    pub fn collapse_to(&mut self, target: PaneId) -> Vec<PaneId> {
        let mut all = Vec::new();
        self.collect_leaves(&mut all);
        let removed: Vec<PaneId> = all.into_iter().filter(|&id| id != target).collect();
        *self = Self::Leaf(target);
        removed
    }

    pub fn collect_leaves(&self, out: &mut Vec<PaneId>) {
        match self {
            Self::Leaf(id) => out.push(*id),
            Self::Split { first, second, .. } => {
                first.collect_leaves(out);
                second.collect_leaves(out);
            }
        }
    }

    pub fn first_leaf(&self) -> PaneId {
        match self {
            Self::Leaf(id) => *id,
            Self::Split { first, .. } => first.first_leaf(),
        }
    }

    /// Splits the leaf matching `target` into a new `Split` containing `target` and `new_pane`.
    pub fn split_leaf(
        &mut self,
        target: PaneId,
        new_pane: PaneId,
        direction: SplitDirection,
        split_id: u64,
    ) -> bool {
        match self {
            Self::Leaf(id) if *id == target => {
                *self = Self::Split {
                    id: split_id,
                    direction,
                    ratio: 0.5,
                    first: Box::new(Self::Leaf(target)),
                    second: Box::new(Self::Leaf(new_pane)),
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Split { first, second, .. } => {
                first.split_leaf(target, new_pane, direction, split_id)
                    || second.split_leaf(target, new_pane, direction, split_id)
            }
        }
    }

    /// Removes `target` leaf from the tree if there is more than one leaf.
    /// Returns `Some(fallback_pane_id)` if removed, or `None` if `target` was the only leaf or not found.
    pub fn remove_leaf(&mut self, target: PaneId) -> Option<PaneId> {
        match self {
            Self::Leaf(_) => None,
            Self::Split { first, second, .. } => {
                if matches!(**first, Self::Leaf(id) if id == target) {
                    let replacement = second.as_ref().clone();
                    let next_focus = replacement.first_leaf();
                    *self = replacement;
                    return Some(next_focus);
                }
                if matches!(**second, Self::Leaf(id) if id == target) {
                    let replacement = first.as_ref().clone();
                    let next_focus = replacement.first_leaf();
                    *self = replacement;
                    return Some(next_focus);
                }
                first
                    .remove_leaf(target)
                    .or_else(|| second.remove_leaf(target))
            }
        }
    }

    /// Computes screen rectangles for every leaf in the split tree.
    pub fn compute_rects(&self, bounds: Rect, divider_thickness: f32, out: &mut Vec<(PaneId, Rect)>) {
        match self {
            Self::Leaf(id) => out.push((*id, bounds)),
            Self::Split {
                direction,
                ratio,
                first,
                second,
                ..
            } => {
                let (r1, _, r2) = split_rect(bounds, *direction, *ratio, divider_thickness);
                first.compute_rects(r1, divider_thickness, out);
                second.compute_rects(r2, divider_thickness, out);
            }
        }
    }

    /// Finds the nearest neighboring pane in `dir` relative to `current` given layout `bounds`.
    pub fn find_neighbor(
        &self,
        bounds: Rect,
        divider_thickness: f32,
        current: PaneId,
        dir: NavDirection,
    ) -> Option<PaneId> {
        let mut rects = Vec::new();
        self.compute_rects(bounds, divider_thickness, &mut rects);
        let current_rect = rects.iter().find(|(id, _)| *id == current)?.1;
        let curr_center = current_rect.center();

        let mut best: Option<(PaneId, f32)> = None;
        for &(id, rect) in &rects {
            if id == current {
                continue;
            }
            let c = rect.center();
            let valid = match dir {
                NavDirection::Left => c.x < curr_center.x - 1.0,
                NavDirection::Right => c.x > curr_center.x + 1.0,
                NavDirection::Up => c.y < curr_center.y - 1.0,
                NavDirection::Down => c.y > curr_center.y + 1.0,
            };
            if !valid {
                continue;
            }

            // Prefer panes that overlap along the perpendicular axis.
            let (primary, secondary) = match dir {
                NavDirection::Left | NavDirection::Right => {
                    let dx = (c.x - curr_center.x).abs();
                    let dy = (c.y - curr_center.y).abs();
                    (dx, dy)
                }
                NavDirection::Up | NavDirection::Down => {
                    let dy = (c.y - curr_center.y).abs();
                    let dx = (c.x - curr_center.x).abs();
                    (dy, dx)
                }
            };
            let score = primary + secondary * 2.5;
            if best.map_or(true, |(_, best_score)| score < best_score) {
                best = Some((id, score));
            }
        }
        best.map(|(id, _)| id)
    }
}

pub fn split_rect(bounds: Rect, direction: SplitDirection, ratio: f32, divider: f32) -> (Rect, Rect, Rect) {
    let ratio = ratio.clamp(0.12, 0.88);
    match direction {
        SplitDirection::Horizontal => {
            let usable = (bounds.width() - divider).max(2.0);
            let first_w = (usable * ratio).round();
            let first = Rect::from_min_max(
                bounds.min,
                eframe::egui::pos2(bounds.min.x + first_w, bounds.max.y),
            );
            let div = Rect::from_min_max(
                eframe::egui::pos2(first.max.x, bounds.min.y),
                eframe::egui::pos2((first.max.x + divider).min(bounds.max.x), bounds.max.y),
            );
            let second = Rect::from_min_max(
                eframe::egui::pos2(div.max.x, bounds.min.y),
                bounds.max,
            );
            (first, div, second)
        }
        SplitDirection::Vertical => {
            let usable = (bounds.height() - divider).max(2.0);
            let first_h = (usable * ratio).round();
            let first = Rect::from_min_max(
                bounds.min,
                eframe::egui::pos2(bounds.max.x, bounds.min.y + first_h),
            );
            let div = Rect::from_min_max(
                eframe::egui::pos2(bounds.min.x, first.max.y),
                eframe::egui::pos2(bounds.max.x, (first.max.y + divider).min(bounds.max.y)),
            );
            let second = Rect::from_min_max(
                eframe::egui::pos2(bounds.min.x, div.max.y),
                bounds.max,
            );
            (first, div, second)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn split_and_remove_preserves_tree_integrity() {
        let mut tree = SplitNode::leaf(1);
        assert_eq!(tree.leaf_count(), 1);
        assert!(tree.remove_leaf(1).is_none());

        assert!(tree.split_leaf(1, 2, SplitDirection::Horizontal, 100));
        assert!(tree.split_leaf(2, 3, SplitDirection::Vertical, 101));
        assert_eq!(tree.leaf_count(), 3);

        let mut leaves = Vec::new();
        tree.collect_leaves(&mut leaves);
        assert_eq!(leaves, vec![1, 2, 3]);

        let focus = tree.remove_leaf(2);
        assert_eq!(focus, Some(3));
        assert_eq!(tree.leaf_count(), 2);

        let focus2 = tree.remove_leaf(1);
        assert_eq!(focus2, Some(3));
        assert_eq!(tree.leaf_count(), 1);
    }

    #[test]
    fn collapse_to_cancels_all_other_splits() {
        let mut tree = SplitNode::leaf(1);
        tree.split_leaf(1, 2, SplitDirection::Horizontal, 100);
        tree.split_leaf(2, 3, SplitDirection::Vertical, 101);
        let removed = tree.collapse_to(2);
        assert_eq!(removed, vec![1, 3]);
        assert_eq!(tree.leaf_count(), 1);
        assert_eq!(tree.first_leaf(), 2);
    }

    #[test]
    fn find_neighbor_navigates_grid() {
        let mut tree = SplitNode::leaf(1);
        tree.split_leaf(1, 2, SplitDirection::Horizontal, 10);
        tree.split_leaf(2, 3, SplitDirection::Vertical, 11);
        let bounds = Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 600.0));

        assert_eq!(
            tree.find_neighbor(bounds, 4.0, 1, NavDirection::Right),
            Some(2)
        );
        assert_eq!(
            tree.find_neighbor(bounds, 4.0, 2, NavDirection::Down),
            Some(3)
        );
        assert_eq!(
            tree.find_neighbor(bounds, 4.0, 3, NavDirection::Up),
            Some(2)
        );
        assert_eq!(
            tree.find_neighbor(bounds, 4.0, 3, NavDirection::Left),
            Some(1)
        );
    }
}
