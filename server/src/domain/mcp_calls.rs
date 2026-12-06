//! The MCP call log (milestone M2, rules: MCP server). Every call of an MCP tool writes one row, reads included, with the
//! caller, the client label, the arguments and the size of the answer. The arguments are kept with long strings cut, so the
//! log never holds a whole note or description. The MCP adapter in `mcp::server` writes it; nothing reads it yet.

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    auth::tokens::TokenKind, domain::validation::without_control_characters, error::AppError,
};

/// Longest text the log keeps, in characters: every string argument, every argument name and the tool name are cut to it.
pub const LOGGED_CHARS: usize = 200;

/// What a logged value that held a credential becomes.
const REDACTED: &str = "[redacted]";

/// The fewest characters of a token body that count as a token. A real body has 43 (32 random bytes, base64url).
const TOKEN_BODY_MIN: usize = 20;

/// Argument names whose values are never logged, whatever they hold: a client may name such an argument.
const SENSITIVE_KEYS: [&str; 4] = ["password", "secret", "token", "authorization"];

/// One call to write.
pub struct NewCall<'a> {
    /// The caller. The MCP endpoint always resolves one, so the call is always attributed.
    pub user_id: Uuid,
    pub client_label: Option<&'a str>,
    pub tool: &'a str,
    /// False when the call answered with a tool error.
    pub ok: bool,
    pub duration_ms: i64,
    /// The arguments as the client sent them. [`record`] cuts the long strings.
    pub args: &'a Value,
    /// The size of the answer in characters.
    pub result_chars: i64,
}

/// The arguments as the log keeps them. Every string and every argument name is cut to [`LOGGED_CHARS`] at any depth, and
/// the log never holds a credential: a token-shaped run of text is replaced wherever it appears, and the value under a
/// sensitive name is replaced whatever it is. Control characters are left out of every text, so the log row can always be
/// written (milestone M4 security review, finding 2). The bearer token itself never gets here, because it travels in a header.
pub fn logged_arguments(args: &Value) -> Value {
    match args {
        Value::String(text) => Value::String(logged_text(text)),
        Value::Array(items) => Value::Array(items.iter().map(logged_arguments).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| {
                    // The name is cleaned before the sensitive check, so that a control character cannot hide a sensitive word.
                    let name = logged_text(key);
                    let logged = if is_sensitive(&name) {
                        Value::String(REDACTED.to_owned())
                    } else {
                        logged_arguments(value)
                    };
                    (name, logged)
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

fn is_sensitive(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    SENSITIVE_KEYS.iter().any(|word| lower.contains(word))
}

/// A logged text. The control characters go first, so that a token split by one is still found; then the tokens are replaced
/// before the cut, so a token that the length limit would split is never left half written in the log.
fn logged_text(text: &str) -> String {
    cut(&redact_tokens(&without_control_characters(text)))
}

fn cut(text: &str) -> String {
    text.chars().take(LOGGED_CHARS).collect()
}

/// `text` with every token-shaped run replaced: one of the known prefixes followed by at least [`TOKEN_BODY_MIN`]
/// characters of the token alphabet.
fn redact_tokens(text: &str) -> String {
    let prefixes: Vec<Vec<char>> = TokenKind::ALL
        .iter()
        .map(|kind| kind.prefix().chars().collect())
        .collect();
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        match token_len_at(&chars, index, &prefixes) {
            Some(len) => {
                out.push_str(REDACTED);
                index += len;
            }
            None => {
                out.push(chars[index]);
                index += 1;
            }
        }
    }
    out
}

/// The length in characters of the token that starts at `start`, when one does.
fn token_len_at(chars: &[char], start: usize, prefixes: &[Vec<char>]) -> Option<usize> {
    prefixes.iter().find_map(|prefix| {
        let end = start + prefix.len();
        if chars.get(start..end)? != prefix.as_slice() {
            return None;
        }
        let body = chars[end..]
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || **c == '-' || **c == '_')
            .count();
        (body >= TOKEN_BODY_MIN).then_some(prefix.len() + body)
    })
}

/// Writes `call` at `at`. Durations and sizes beyond the range of the columns are stored as the largest value.
pub async fn record(db: &PgPool, call: NewCall<'_>, at: DateTime<Utc>) -> Result<(), AppError> {
    let duration_ms = i32::try_from(call.duration_ms).unwrap_or(i32::MAX);
    let result_chars = i32::try_from(call.result_chars).unwrap_or(i32::MAX);
    sqlx::query(
        "INSERT INTO mcp_calls (id, at, user_id, client_label, tool, ok, duration_ms, args, result_chars) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(Uuid::now_v7())
    .bind(at)
    .bind(call.user_id)
    .bind(call.client_label.map(logged_text))
    .bind(logged_text(call.tool))
    .bind(call.ok)
    .bind(duration_ms)
    .bind(logged_arguments(call.args))
    .bind(result_chars)
    .execute(db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn long_strings_are_cut_at_any_depth_and_the_rest_is_kept() {
        let args = json!({
            "title": "x".repeat(LOGGED_CHARS + 50),
            "nested": { "notes": ["ab", "y".repeat(300)] },
            "minutes": 30,
            "billable": true,
        });

        let logged = logged_arguments(&args);

        assert_eq!(logged["title"], "x".repeat(LOGGED_CHARS));
        assert_eq!(logged["nested"]["notes"][0], "ab");
        assert_eq!(logged["nested"]["notes"][1], "y".repeat(LOGGED_CHARS));
        assert_eq!(logged["minutes"], 30);
        assert_eq!(logged["billable"], true);
    }

    #[test]
    fn the_cut_counts_characters_not_bytes() {
        let text = "é".repeat(LOGGED_CHARS + 1);

        assert_eq!(cut(&text).chars().count(), LOGGED_CHARS);
    }

    #[test]
    fn a_token_inside_an_argument_is_replaced_and_the_rest_is_kept() {
        let token = format!("qdp_{}", "a".repeat(43));
        let args = json!({ "note": format!("see {token} now"), "minutes": 30 });

        let logged = logged_arguments(&args);

        assert_eq!(logged["note"], "see [redacted] now");
        assert_eq!(logged["minutes"], 30);
    }

    #[test]
    fn a_known_prefix_without_a_token_body_is_kept() {
        let args = json!({ "note": "qdp_ alone, and qdp_short" });

        assert_eq!(logged_arguments(&args)["note"], "qdp_ alone, and qdp_short");
    }

    #[test]
    fn a_token_is_replaced_before_the_length_limit_would_split_it() {
        let token = format!("qds_{}", "b".repeat(43));
        let args = json!({ "note": format!("{}{token}", "x".repeat(190)) });

        let logged = logged_arguments(&args);

        assert_eq!(logged["note"], format!("{}[redacted]", "x".repeat(190)));
    }

    #[test]
    fn a_value_under_a_sensitive_name_is_never_logged() {
        let args = json!({
            "password": "correct horse",
            "api_token": "anything",
            "Authorization": "Bearer something",
            "minutes": 30,
        });

        let logged = logged_arguments(&args);

        assert_eq!(logged["password"], "[redacted]");
        assert_eq!(logged["api_token"], "[redacted]");
        assert_eq!(logged["Authorization"], "[redacted]");
        assert_eq!(logged["minutes"], 30);
    }

    #[test]
    fn long_argument_names_are_cut_like_long_strings() {
        let mut fields = serde_json::Map::new();
        fields.insert("k".repeat(LOGGED_CHARS + 50), json!(1));

        let logged = logged_arguments(&Value::Object(fields));

        let names: Vec<&String> = logged.as_object().expect("an object").keys().collect();
        assert_eq!(names, vec![&"k".repeat(LOGGED_CHARS)]);
    }

    #[test]
    fn a_control_character_is_left_out_of_a_text_and_a_name() {
        let args = json!({
            "note": "a\u{0}b\u{7}c",
            "pass\u{0}word": "hunter2",
        });

        let logged = logged_arguments(&args);

        assert_eq!(logged["note"], "abc");
        // The name is read without its control character first, so the sensitive value is still replaced.
        assert_eq!(logged["password"], REDACTED);
        assert!(logged.get("pass\u{0}word").is_none());
    }

    #[test]
    fn a_token_split_by_a_control_character_is_still_replaced() {
        let token = format!("qdp_{}", "a".repeat(20));
        let split = format!("{}\u{0}{}", &token[..8], &token[8..]);

        let logged = logged_arguments(&json!({ "note": split }));

        assert_eq!(logged["note"], REDACTED);
    }
}
