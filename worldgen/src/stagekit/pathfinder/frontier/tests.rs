use super::Frontier;

/// The game's list, transcribed literally: the oracle `Frontier` must match pop for pop.
#[derive(Default)]
struct List {
    head: Option<usize>,
    child: Vec<Option<usize>>,
    order: Vec<i32>,
}

impl List {
    fn add(&mut self, item: usize, order: i32) {
        if self.child.len() <= item {
            self.child.resize(item + 1, None);
            self.order.resize(item + 1, 0);
        }
        self.order[item] = order;
        let Some(top) = self.head else {
            self.head = Some(item);
            return;
        };
        if self.child[top].is_none() && order <= self.order[top] {
            self.child[item] = Some(top);
            self.head = Some(item);
            return;
        }
        let mut cursor = top;
        while let Some(next) = self.child[cursor] {
            if self.order[next] < order {
                cursor = next;
            } else {
                break;
            }
        }
        self.child[item] = self.child[cursor];
        self.child[cursor] = Some(item);
    }

    fn pop(&mut self) -> Option<usize> {
        let top = self.head?;
        self.head = self.child[top].take();
        Some(top)
    }
}

/// Random interleavings of adds and pops over a narrow order range, so ties, the pinned head and
/// the single-item prepend all fire constantly.
#[test]
fn frontier_pops_exactly_as_the_list_does() {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |bound: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % bound
    };
    let mut pops = 0usize;
    for trial in 0..2000 {
        let (mut list, mut frontier) = (List::default(), Frontier::default());
        let spread = 1 + (trial % 7) as u64;
        let mut item = 0usize;
        for _ in 0..(20 + next(400)) {
            if next(3) == 0 {
                let (a, b) = (list.pop(), frontier.pop());
                assert_eq!(a, b, "trial {trial}");
                pops += 1;
            } else {
                let order = next(spread) as i32;
                list.add(item, order);
                frontier.add(item, order);
                item += 1;
            }
        }
        loop {
            let (a, b) = (list.pop(), frontier.pop());
            assert_eq!(a, b, "trial {trial} drain");
            if a.is_none() {
                break;
            }
            pops += 1;
        }
    }
    assert!(pops > 100_000);
}

#[test]
fn equal_orders_pop_newest_first_behind_a_pinned_head() {
    let mut f = Frontier::default();
    f.add(0, 5);
    f.add(1, 5); // prepend: the list held one item and 5 <= 5
    f.add(2, 1); // cannot displace the head once it has a child
    f.add(3, 5);
    assert_eq!([f.pop(), f.pop(), f.pop(), f.pop(), f.pop()], [Some(1), Some(2), Some(3), Some(0), None]);
}

/// Pop orders the rail ring and powerline ports pinned before they shared this heap.
#[test]
fn head_is_sticky_once_it_has_a_child() {
    let drain = |orders: &[i32]| {
        let mut f = Frontier::default();
        for (item, &order) in orders.iter().enumerate() {
            f.add(item, order);
        }
        std::iter::from_fn(|| f.pop()).map(|item| orders[item]).collect::<Vec<_>>()
    };
    assert_eq!(drain(&[5, 9, 1]), [5, 1, 9]);
    assert_eq!(drain(&[9, 1, 5]), [1, 5, 9]);
    assert_eq!(drain(&[1, 7, 4, 4]), [1, 4, 4, 7]);
    assert_eq!(drain(&[5, 5, 3]), [5, 3, 5]);
    assert_eq!(drain(&[9, 1, 2]), [1, 2, 9]);
}
