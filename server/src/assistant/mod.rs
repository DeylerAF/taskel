//! The ticket assistant's adapters to the outside world (SPEC section 3, milestone M6). `providers` holds the three provider profiles,
//! their constants, errors and HTTP client; `messages` builds the request of each profile and sends it with the retry rules; `sse`
//! reads the event stream and `stream` builds the answer from its events. `chat` translates the Messages request and events to and
//! from the Chat Completions format of the Gemini profile. The rules that use them live in `domain`.

pub mod chat;
pub mod messages;
pub mod prompt;
pub mod providers;
pub mod sse;
pub mod stream;
