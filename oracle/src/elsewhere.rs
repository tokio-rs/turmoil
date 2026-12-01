//! What stands in for `confine.rs` where there is no real arm.

use crate::job::Setup;

/// Nothing: no real run is made here.
pub(crate) fn confine(_: &Setup) {}

/// Nothing: what becomes of a core is up to Linux.
pub(crate) fn coreless() {}
