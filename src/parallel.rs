//! The same question about many things, asked a few at a time.

use std::sync::atomic::{AtomicUsize, Ordering};

/// How many questions run at once, when the caller has no limit of its own.
pub const AT_ONCE: usize = 8;

/// `ask` about each item, at most `limit` at once. The answers are in the
/// order of the items, whichever came first.
pub fn map<T: Sync, R: Send>(items: &[T], limit: usize, ask: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut answers = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(at) else {
                return answers;
            };
            answers.push((at, ask(item)));
        }
    };
    let mut answers: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..limit.min(items.len()))
            .map(|_| scope.spawn(work))
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    answers.sort_by_key(|(at, _)| *at);
    answers.into_iter().map(|(_, answer)| answer).collect()
}

#[cfg(test)]
mod tests;
