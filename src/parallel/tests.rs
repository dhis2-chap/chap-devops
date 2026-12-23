use super::*;
use std::time::Duration;

/// The questions overlap, no more than the limit at once, and the answers
/// keep the order of the items.
#[test]
fn the_answers_keep_their_order_and_the_limit_holds() {
    let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let items: Vec<u64> = (0..12).collect();
    let answers = map(&items, 3, |item| {
        let running = now.fetch_add(1, Ordering::SeqCst) + 1;
        most.fetch_max(running, Ordering::SeqCst);
        // The first ones take the longest, so they answer last.
        std::thread::sleep(Duration::from_millis(5 * (12 - item)));
        now.fetch_sub(1, Ordering::SeqCst);
        item * 2
    });
    assert_eq!(answers, items.iter().map(|i| i * 2).collect::<Vec<_>>());
    let most = most.load(Ordering::SeqCst);
    assert!((2..=3).contains(&most), "{most} at once");

    assert!(map(&[] as &[u64], 3, |item| *item).is_empty());
}
