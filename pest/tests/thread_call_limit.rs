// pest. The Elegant Parser
//
// Licensed under the Apache License, Version 2.0
// <LICENSE-APACHE or http://www.apache.org/licenses/LICENSE-2.0> or the MIT
// license <LICENSE-MIT or http://opensource.org/licenses/MIT>, at your
// option. All files in the project carrying such notice may not be copied,
// modified, or distributed except according to those terms.

//! Per-thread call limits and the call count of the last parse.

#![cfg(feature = "std")]
// ParserState::match_range takes Range<char> but includes its end character.
#![allow(clippy::almost_complete_range)]

use core::num::NonZeroUsize;
use pest::error::ErrorVariant;
use pest::{
    ParseResult, ParserState, last_parse_calls, set_call_limit, set_thread_call_limit,
    set_thread_short_error_lines, state,
};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
enum Rule {
    A,
}

type ParseFn = for<'i> fn(Box<ParserState<'i, Rule>>) -> ParseResult<Box<ParserState<'i, Rule>>>;

// Parse the whole input, including its end. Upstream makes a refused call
// fail the entire parse, even when a repetition could otherwise stop.
fn many_a(s: Box<ParserState<'_, Rule>>) -> ParseResult<Box<ParserState<'_, Rule>>> {
    s.sequence(|s| {
        s.repeat(|s| s.rule(Rule::A, |s| s.match_string("a")))
            .and_then(|s| s.end_of_input())
    })
}

fn parse(input: &str) -> Result<(), ErrorVariant<Rule>> {
    state(input, many_a).map(drop).map_err(|e| e.variant)
}

fn limit(n: usize) -> Option<NonZeroUsize> {
    NonZeroUsize::new(n)
}

fn call_limit_reached(result: Result<(), ErrorVariant<Rule>>) -> bool {
    matches!(result, Err(ErrorVariant::CustomError { message }) if message == "call limit reached")
}

// One test function: the process-wide limit is shared by every test thread.
#[test]
fn thread_limit_overrides_process_limit_and_reports_calls() {
    let input = "a".repeat(100);

    // No limit anywhere: nothing is counted.
    assert_eq!(parse(&input), Ok(()));
    assert_eq!(last_parse_calls(), 0);

    // A per-thread limit counts calls and rejects once it is reached.
    assert_eq!(set_thread_call_limit(limit(1_000)), None);
    assert_eq!(parse(&input), Ok(()));
    let calls = last_parse_calls();
    assert!(calls > 100, "{calls}");
    // Cut halfway: a refused repetition call fails the entire parse.
    set_thread_call_limit(limit(calls / 2));
    assert!(call_limit_reached(parse(&input)));
    assert_eq!(last_parse_calls(), calls / 2);
    set_thread_call_limit(limit(calls));
    assert_eq!(parse(&input), Ok(()));

    // The per-thread limit takes precedence over a smaller process-wide one,
    // and other threads see only the process-wide one.
    set_call_limit(limit(10));
    assert_eq!(parse(&input), Ok(()));
    let other = std::thread::spawn({
        let input = input.clone();
        move || (call_limit_reached(parse(&input)), last_parse_calls())
    });
    assert_eq!(other.join().unwrap(), (true, 10));
    assert_eq!(last_parse_calls(), calls);

    // Clearing the per-thread limit returns it and falls back to the global one.
    assert_eq!(set_thread_call_limit(None), limit(calls));
    assert!(call_limit_reached(parse(&input)));
    set_call_limit(None);
    assert_eq!(parse(&input), Ok(()));
    assert_eq!(last_parse_calls(), 0);
}

// Builtin matches call no rule; every iteration of a repetition counts, and a
// skip counts each skipped byte, so a long name or comment costs calls in
// proportion to its length.
#[test]
fn repetitions_and_skips_count_per_character() {
    fn letters(s: Box<ParserState<'_, Rule>>) -> ParseResult<Box<ParserState<'_, Rule>>> {
        s.sequence(|s| {
            s.repeat(|s| s.match_range('a'..'z'))
                .and_then(|s| s.end_of_input())
        })
    }
    fn skipped(s: Box<ParserState<'_, Rule>>) -> ParseResult<Box<ParserState<'_, Rule>>> {
        s.sequence(|s| s.skip_until(&["*/"]).and_then(|s| s.match_string("*/")))
    }
    let count = |parser: ParseFn, input: &str| {
        let previous = set_thread_call_limit(limit(usize::MAX));
        let ok = state(input, parser).is_ok();
        let calls = last_parse_calls();
        set_thread_call_limit(previous);
        assert!(ok, "{input}");
        calls
    };
    let short = count(letters, &"x".repeat(10));
    let long = count(letters, &"x".repeat(1_010));
    assert_eq!(long - short, 1_000);
    let short = count(skipped, &format!("{}*/", " ".repeat(10)));
    let long = count(skipped, &format!("{}*/", " ".repeat(1_010)));
    assert_eq!(long - short, 1_000);

    // A limit cuts a long repetition short.
    set_thread_call_limit(limit(100));
    assert!(state(&"x".repeat(1_000), letters).is_err());
    // A skip counts its bytes only up to the limit: the count
    // reports the limit, as for any other parse that reached it.
    assert!(state(&format!("{}*/", " ".repeat(1_000)), skipped).is_ok());
    assert_eq!(last_parse_calls(), 100);
    set_thread_call_limit(None);
}

// Short error lines: a failed parse reports its source line
// only up to the error position; variant, location and line/column stay.
#[test]
fn short_error_lines_end_at_the_error() {
    // A thread limit, so a process limit another test sets cannot apply.
    set_thread_call_limit(limit(usize::MAX));
    let input = format!("{}b{}", "a".repeat(10), "c".repeat(100_000));
    let full = state(&input, many_a).unwrap_err();
    assert!(!set_thread_short_error_lines(true));
    let short = state(&input, many_a).unwrap_err();
    assert!(set_thread_short_error_lines(false));
    assert_eq!(full.line(), input);
    assert_eq!(short.line(), "a".repeat(10));
    assert_eq!(
        (&short.variant, &short.location),
        (&full.variant, &full.location)
    );
    assert_eq!(short.line_col, full.line_col);
    // Off again: full lines.
    assert_eq!(state(&input, many_a).unwrap_err().line(), input);
    set_thread_call_limit(None);
}

// An exponential grammar re-parses a long primitive-match token on both
// branches. Its call budget must refuse it without exhausting all branches.
#[test]
fn a_limit_bounds_time_with_long_tokens_in_an_exponential_grammar() {
    fn level(
        s: Box<ParserState<'_, Rule>>,
        depth: usize,
    ) -> ParseResult<Box<ParserState<'_, Rule>>> {
        if depth == 0 {
            return s.rule(Rule::A, |s| s.repeat(|s| s.match_range('a'..'z')));
        }
        s.sequence(|s| level(s, depth - 1).and_then(|s| s.match_string("!")))
            .or_else(|s| s.sequence(|s| level(s, depth - 1).and_then(|s| s.match_string("?"))))
    }
    fn statement(s: Box<ParserState<'_, Rule>>) -> ParseResult<Box<ParserState<'_, Rule>>> {
        level(s, 40)
    }
    let input = "x".repeat(100_000);
    let previous = set_thread_call_limit(limit(200_000));
    let started = std::time::Instant::now();
    let result = state(&input, statement);
    let elapsed = started.elapsed();
    set_thread_call_limit(previous);
    assert!(call_limit_reached(result.map(drop).map_err(|e| e.variant)));
    assert!(elapsed < std::time::Duration::from_secs(1), "{elapsed:?}");
}
