# completion-queue-no-size-hint: io-uring's CompletionQueue is an ExactSizeIterator whose size_hint is the number of completions it holds; turmoil's implements next() alone, so its size_hint is the default (0, None) (crates/turmoil-io-uring/src/cqueue.rs:100)
  submit: Ok(2)
  completions: 2
- size hint: (2, Some(2))
+ size hint: (0, None)
  taken: [1, 2]
- size hint then: (0, Some(0))
+ size hint then: (0, None)
