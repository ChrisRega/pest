// pest. The Elegant Parser
//
// Licensed under the Apache License, Version 2.0
// <LICENSE-APACHE or http://www.apache.org/licenses/LICENSE-2.0> or the MIT
// license <LICENSE-MIT or http://opensource.org/licenses/MIT>, at your
// option. All files in the project carrying such notice may not be copied,
// modified, or distributed except according to those terms.

//! Per-thread parser settings and the call count of the last parse.

use core::cell::Cell;
use core::num::NonZeroUsize;

std::thread_local! {
    /// Per-thread call limit; 0 uses the process-wide `set_call_limit`.
    pub(crate) static THREAD_CALL_LIMIT: Cell<usize> = const { Cell::new(0) };
    /// Calls counted by the last `state` parse that finished on this thread.
    pub(crate) static LAST_PARSE_CALLS: Cell<usize> = const { Cell::new(0) };
    /// Whether a failed parse reports its source line only up to the error.
    pub(crate) static SHORT_ERROR_LINES: Cell<bool> = const { Cell::new(false) };
}

/// Sets the call limit for parses started later on the current thread, taking
/// precedence over the process-wide [`set_call_limit`](crate::set_call_limit)
/// for this thread only; `None` falls back to it. Returns the previous
/// per-thread limit, so callers can restore it.
pub fn set_thread_call_limit(limit: Option<NonZeroUsize>) -> Option<NonZeroUsize> {
    NonZeroUsize::new(THREAD_CALL_LIMIT.with(|c| c.replace(limit.map_or(0, NonZeroUsize::get))))
}

/// The calls counted by the last parse that [`state`](crate::state) finished
/// on the current thread, successful or not: 0 when no limit (per-thread or
/// process-wide) was active, and at most the limit. A parse that reached its
/// limit reports the limit. A count equal to the limit need not mean refusal:
/// the last permitted call may complete the parse. Callers accounting across
/// parses can set the limit one above the remaining allowance and compare the
/// returned count with that limit.
pub fn last_parse_calls() -> usize {
    LAST_PARSE_CALLS.with(Cell::get)
}

/// Sets whether a failed parse on the current thread reports its source line
/// ([`Error::line`](crate::error::Error::line) and the formatted message) only
/// up to the error position instead of to the end of the line. Returns the
/// previous setting, so callers can restore it.
///
/// By default the stored source line includes text after the error position.
/// Probe callers that discard errors can instead retain only its prefix.
/// The parse result, error variant, location and line/column are unchanged.
/// This option is not a parse deadline.
pub fn set_thread_short_error_lines(short: bool) -> bool {
    SHORT_ERROR_LINES.with(|c| c.replace(short))
}
