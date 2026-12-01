# packets-wait-for-a-tick: on the real system the bytes are there once they are written and a yield lets the reactor see them, so a loop that tries and yields ends; fixture::lo moves packets only once every task is parked and its paused clock has gone on a tick, which a task that keeps yielding never lets happen, so the loop spins for ever (crates/turmoil-net/src/fixture/mod.rs:80)
- read: Ok(b"hello")
+ !! livelocked
