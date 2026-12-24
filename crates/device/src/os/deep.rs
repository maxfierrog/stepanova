//! # Deep Module
//!
//! Threads that read books. What reads them calls itself for each thing held
//! in another, and a file can hold as many in one another as it likes: past
//! the end of a thread's stack the process ends, and nothing catches that.
//! The server refuses what takes more than a small part of the stack given
//! here.

use std::io;
use std::thread::Builder;
use std::thread::JoinHandle;

/* CONSTANTS */

/// How large the stack of such a thread is, in bytes, of which only what is
/// used takes memory: eight times what a thread has otherwise.
const STACK: usize = 16 << 20;

/* IMPLEMENTATIONS */

/// Starts `work` on a thread of its own that may read books.
pub(crate) fn deep<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> io::Result<JoinHandle<T>> {
    Builder::new()
        .stack_size(STACK)
        .spawn(work)
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::hash::Hash;
    use stepanova_pdf::book::Book;
    use stepanova_pdf::book::Bytes;
    use stepanova_pdf::pack::chained;

    #[test]
    fn a_book_that_ends_other_threads_is_read_on_one_of_these() {
        let bytes = chained(3000);
        let media = Hash::of(&bytes);
        let read = deep(move || Book::open(Bytes::new(bytes), media));
        let book = read.unwrap().join().unwrap();
        assert_eq!(book.unwrap().count(), 1);
    }
}
