//! Automatic placement on the original 632 × 420 table.
#[derive(Clone, Copy)]
pub(crate) enum AutoLayout {
    Menu,
    Enemy,
}

impl AutoLayout {
    pub(crate) fn coordinates(self, index: usize, count: usize) -> (i32, i32) {
        // Card width plus the five-pixel gap, and the two possible first-row heights.
        let (stride, single_y, upper_y) = match self {
            Self::Menu => (85, 85, 27),
            Self::Enemy => (100, 75, 7),
        };
        let (column, columns, y) = if count <= 6 {
            (index, count, single_y)
        } else {
            let first = count.div_ceil(2);
            if index < first {
                (index, first, upper_y)
            } else {
                (index - first, count - first, 142)
            }
        };
        let left = (632 + 5 - stride * columns as i32).div_euclid(2);
        (left + stride * column as i32, y)
    }
}

// IDs include hidden cards. Only visible cards occupy automatic layout slots.
pub(crate) struct VisibleCards {
    slots: Vec<Option<usize>>,
    count: usize,
}

impl VisibleCards {
    pub(crate) fn new(total: usize) -> Self {
        Self {
            slots: vec![None; total],
            count: 0,
        }
    }

    pub(crate) fn show(&mut self, id: usize) {
        self.slots[id] = Some(self.count);
        self.count += 1;
    }

    pub(crate) fn count(&self) -> usize {
        self.count
    }

    pub(crate) fn contains(&self, id: usize) -> bool {
        self.slots[id].is_some()
    }

    pub(crate) fn coordinates(&self, id: usize, layout: AutoLayout) -> (i32, i32) {
        self.slots[id].map_or((0, 0), |slot| layout.coordinates(slot, self.count))
    }
}

#[cfg(test)]
mod tests {
    use super::{AutoLayout::*, VisibleCards};

    #[test]
    fn rows_center_independently_and_keep_the_extra_card_on_top() {
        assert_eq!(Menu.coordinates(0, 6), (63, 85));
        assert_eq!(Enemy.coordinates(5, 6), (518, 75));
        assert_eq!(Menu.coordinates(3, 7), (403, 27));
        assert_eq!(Menu.coordinates(4, 7), (191, 142));
        assert_eq!(Enemy.coordinates(3, 7), (418, 7));
        assert_eq!(Enemy.coordinates(4, 7), (168, 142));
        assert_eq!(Menu.coordinates(0, 16), (-22, 27));
    }

    #[test]
    fn hidden_cards_keep_the_origin_without_consuming_slots() {
        let mut cards = VisibleCards::new(3);
        cards.show(0);
        cards.show(2);
        assert!(!cards.contains(1));
        assert_eq!(cards.coordinates(1, Menu), (0, 0));
        assert_eq!(cards.coordinates(2, Menu), (318, 85));
        assert_eq!(cards.coordinates(2, Enemy), (318, 75));
    }
}
