//! Authentication mechanics of milestone M1: the token format, password hashing and the login limiter. Nothing here
//! runs SQL or decides what an actor may do; those rules live in `domain`.

pub mod limiter;
pub mod passwords;
pub mod tokens;
