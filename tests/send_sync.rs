//! The engine instance moves between threads and is shared by reference: a lane's instance is built on one thread and
//! runs on another, and the executor shares the run as an `Arc`.

use relentless::prelude::*;

fn assert_send_sync<T: Send + Sync>() {}

/// `Relentless` is `Send + Sync`: this fails to compile when a field stops being.
#[test]
fn the_engine_instance_is_send_and_sync() {
    assert_send_sync::<Relentless>();
}
