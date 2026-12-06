//! The ticket assistant's adapters to the outside world (SPEC section 3, milestone M6). `providers` holds the two provider profiles,
//! their constants, errors and HTTP client; `messages` builds the Messages request of each profile and sends it with the retry
//! rules; `sse` reads the event stream and `stream` builds the answer from its events. The rules that use them live in `domain`.

pub mod messages;
pub mod prompt;
pub mod providers;
pub mod sse;
pub mod stream;
