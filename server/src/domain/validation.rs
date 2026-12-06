//! Input rules of the identity services (milestone M1, rules). Every check names the field it reports, so the API answers
//! `validation` with `fields` the frontend can show next to the input.

use chrono::NaiveTime;
use chrono_tz::Tz;

use crate::error::AppError;

/// The message of a text that holds a control character.
pub const CONTROL_CHARACTERS_MESSAGE: &str =
    "Remove the control characters from this text. Only tabs and line breaks are allowed.";

/// Whether `ch` is a control character that a text may not keep: NUL and the others, except tab, line feed and carriage return.
fn is_refused_control(ch: char) -> bool {
    ch.is_control() && !matches!(ch, '\t' | '\n' | '\r')
}

/// Whether `text` holds a control character that a text may not keep (see [`no_control_characters`]).
pub fn has_control_character(text: &str) -> bool {
    text.chars().any(is_refused_control)
}

/// Refuses a text field that holds a control character: NUL and the other control characters, except tab, line feed and
/// carriage return, which stay text (milestone M4-0S, item 2). PostgreSQL cannot store a NUL, so before this check a JSON
/// `\u0000` reached the database and answered a server error. The error names `field`.
pub fn no_control_characters(field: &str, text: &str) -> Result<(), AppError> {
    if has_control_character(text) {
        Err(AppError::field(field, CONTROL_CHARACTERS_MESSAGE))
    } else {
        Ok(())
    }
}

/// `text` without the control characters that [`no_control_characters`] refuses. The logs keep this form of every text that a
/// client sent: PostgreSQL cannot store a NUL in text or in jsonb, so a log row with one would never be written (milestone M4
/// security review, finding 2).
pub fn without_control_characters(text: &str) -> String {
    text.chars().filter(|ch| !is_refused_control(*ch)).collect()
}

/// Longest label of a model connection, in characters.
pub const CONNECTION_LABEL_MAX_CHARS: usize = 80;

/// Shortest and longest provider key, in characters (milestone M6-S; the shortest is 16 since M5-0S, item 4, so the hint of the last
/// four characters shows at most a quarter of a key). A provider key is printable ASCII without spaces.
pub const API_KEY_CHARS: std::ops::RangeInclusive<usize> = 16..=512;

/// Longest model ID, in characters.
pub const MODEL_ID_MAX_CHARS: usize = 120;

/// Trims the label of a model connection; 1 to 80 characters remain (milestone M6-S).
pub fn connection_label(raw: &str) -> Result<String, AppError> {
    no_control_characters("label", raw)?;
    let trimmed = raw.trim();
    if (1..=CONNECTION_LABEL_MAX_CHARS).contains(&trimmed.chars().count()) {
        Ok(trimmed.to_owned())
    } else {
        Err(AppError::field(
            "label",
            "Use a label of 1 to 80 characters.",
        ))
    }
}

/// Trims a provider key. It is printable ASCII without spaces, 8 to 512 characters: a key is copied from the provider, so
/// anything else is a mistake, and the message never shows the text.
pub fn api_key(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if API_KEY_CHARS.contains(&trimmed.chars().count())
        && trimmed.bytes().all(|byte| byte.is_ascii_graphic())
    {
        Ok(trimmed.to_owned())
    } else {
        Err(AppError::field(
            "api_key",
            "Enter the key as the provider gives it: 16 to 512 characters, with no spaces.",
        ))
    }
}

/// Trims a model ID. The providers' IDs are ASCII: a letter or a digit first, then letters, digits, dots, colons, underscores
/// and hyphens. The panel offers the providers' lists, but the ID itself is free text (milestone M6, Providers).
pub fn model_id(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    let mut chars = trimmed.chars();
    let well_formed = trimmed.chars().count() <= MODEL_ID_MAX_CHARS
        && chars.next().is_some_and(|ch| ch.is_ascii_alphanumeric())
        && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | ':' | '_' | '-'));
    if well_formed {
        Ok(trimmed.to_owned())
    } else {
        Err(AppError::field(
            "model",
            "Use the model ID of the provider, for example claude-opus-5-5.",
        ))
    }
}

/// Longest display name in characters.
pub const NAME_MAX_CHARS: usize = 120;

/// Shortest password in characters.
pub const PASSWORD_MIN_CHARS: usize = 10;

/// Longest password in characters.
pub const PASSWORD_MAX_CHARS: usize = 200;

/// Longest e-mail address in characters.
const EMAIL_MAX_CHARS: usize = 254;

/// Longest name of a personal token in characters.
pub const TOKEN_NAME_MAX_CHARS: usize = 80;

/// Lifetime of a personal token when the request does not give one, in days.
pub const TOKEN_DEFAULT_DAYS: i64 = 90;

/// Shortest and longest lifetime of a personal token, in days.
const TOKEN_DAYS_RANGE: std::ops::RangeInclusive<i64> = 1..=365;

/// Trims an e-mail address and checks its shape: ASCII only, one `@`, a local part, and a domain with at least one dot and
/// no empty label. The result is the trimmed address as typed; the database compares addresses case-insensitively.
/// Only ASCII is accepted because the login limiter folds case by lowercasing the address, and for ASCII that folds the
/// same way as the `citext` column. A non-ASCII spelling would otherwise get a counter of its own.
pub fn email(raw: &str) -> Result<String, AppError> {
    // NUL is ASCII, so the shape check below would let it through, and PostgreSQL cannot store it: the control character check
    // comes first (milestone M6-0S, item 5).
    no_control_characters("email", raw)?;
    let trimmed = raw.trim();
    let well_formed = trimmed.is_ascii()
        && trimmed.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && !domain.contains('@')
                && domain.contains('.')
                && domain.split('.').all(|label| !label.is_empty())
        })
        && !trimmed.chars().any(char::is_whitespace);
    if !well_formed || trimmed.chars().count() > EMAIL_MAX_CHARS {
        return Err(AppError::field("email", "Enter a valid e-mail address."));
    }
    Ok(trimmed.to_owned())
}

/// Trims a display name; 1 to 120 characters remain.
pub fn name(raw: &str) -> Result<String, AppError> {
    no_control_characters("name", raw)?;
    let trimmed = raw.trim();
    if (1..=NAME_MAX_CHARS).contains(&trimmed.chars().count()) {
        Ok(trimmed.to_owned())
    } else {
        Err(AppError::field(
            "name",
            "Use a name of 1 to 120 characters.",
        ))
    }
}

/// Checks a new password: 10 to 200 characters, and not the e-mail address of the account (ignoring case). `field`
/// names the input in the error, for example `password` or `new_password`.
pub fn new_password(field: &str, password: &str, email: &str) -> Result<(), AppError> {
    let length = password.chars().count();
    if !(PASSWORD_MIN_CHARS..=PASSWORD_MAX_CHARS).contains(&length) {
        return Err(AppError::field(field, "Use 10 to 200 characters."));
    }
    if password.to_lowercase() == email.trim().to_lowercase() {
        return Err(AppError::field(
            field,
            "Must differ from your e-mail address.",
        ));
    }
    Ok(())
}

/// Parses an IANA time zone name, such as `America/Costa_Rica`.
pub fn timezone(raw: &str) -> Result<Tz, AppError> {
    raw.trim().parse::<Tz>().map_err(|_| {
        AppError::field(
            "timezone",
            "Choose a time zone from the IANA list, for example America/Costa_Rica.",
        )
    })
}

/// Trims the name of a personal token; 1 to 80 characters remain.
pub fn token_name(raw: &str) -> Result<String, AppError> {
    no_control_characters("name", raw)?;
    let trimmed = raw.trim();
    if (1..=TOKEN_NAME_MAX_CHARS).contains(&trimmed.chars().count()) {
        Ok(trimmed.to_owned())
    } else {
        Err(AppError::field("name", "Use a name of 1 to 80 characters."))
    }
}

/// The lifetime of a personal token in days: the requested value, or 90 when none is given. Only 1 to 365 is valid.
pub fn token_days(requested: Option<i64>) -> Result<i64, AppError> {
    let days = requested.unwrap_or(TOKEN_DEFAULT_DAYS);
    if TOKEN_DAYS_RANGE.contains(&days) {
        Ok(days)
    } else {
        Err(AppError::field(
            "expires_in_days",
            "Use a number of days from 1 to 365.",
        ))
    }
}

/// Most items one page of earlier messages or comments returns (milestone M4-0S, item 6). A page asks for 1 to this many.
pub const THREAD_PAGE_MAX: i64 = 50;

/// The size of a page of earlier messages or comments: the requested `limit`, or the most when none is given. Only 1 to 50 is
/// valid (`validation` on `limit`).
pub fn thread_page_size(requested: Option<i64>) -> Result<i64, AppError> {
    let limit = requested.unwrap_or(THREAD_PAGE_MAX);
    if (1..=THREAD_PAGE_MAX).contains(&limit) {
        Ok(limit)
    } else {
        Err(AppError::field("limit", "Use a limit from 1 to 50."))
    }
}

/// Longest task title in characters (the `tasks` CHECK of `0003_work.sql`).
pub const TASK_TITLE_MAX_CHARS: usize = 200;

/// Longest task description in characters (the `tasks` CHECK).
pub const TASK_DESCRIPTION_MAX_CHARS: usize = 50_000;

/// Longest task comment in characters, after trimming (the `task_comments` CHECK).
pub const COMMENT_MAX_CHARS: usize = 20_000;

/// Largest estimate of a task in minutes (the `tasks` CHECK).
pub const ESTIMATE_MAX_MINUTES: i32 = 600_000;

/// Trims a task title; 1 to 200 characters remain.
pub fn task_title(raw: &str) -> Result<String, AppError> {
    no_control_characters("title", raw)?;
    let trimmed = raw.trim();
    if (1..=TASK_TITLE_MAX_CHARS).contains(&trimmed.chars().count()) {
        Ok(trimmed.to_owned())
    } else {
        Err(AppError::field(
            "title",
            "Use a title of 1 to 200 characters.",
        ))
    }
}

/// Checks a task description: at most 50 000 characters. The text is kept as written, Markdown included.
pub fn task_description(raw: &str) -> Result<String, AppError> {
    no_control_characters("description", raw)?;
    if raw.chars().count() <= TASK_DESCRIPTION_MAX_CHARS {
        Ok(raw.to_owned())
    } else {
        Err(AppError::field(
            "description",
            "Use at most 50000 characters.",
        ))
    }
}

/// Longest project description in characters (the `projects` CHECK of `0004_project_description_limit.sql`).
pub const PROJECT_DESCRIPTION_MAX_CHARS: usize = 50_000;

/// Checks a project description: at most 50 000 characters, the same limit as a task's. The text is kept as written.
pub fn project_description(raw: &str) -> Result<String, AppError> {
    no_control_characters("description", raw)?;
    if raw.chars().count() <= PROJECT_DESCRIPTION_MAX_CHARS {
        Ok(raw.to_owned())
    } else {
        Err(AppError::field(
            "description",
            "Use at most 50000 characters.",
        ))
    }
}

/// Checks an estimate in minutes: 0 to 600 000.
pub fn estimate_minutes(minutes: i32) -> Result<i32, AppError> {
    if (0..=ESTIMATE_MAX_MINUTES).contains(&minutes) {
        Ok(minutes)
    } else {
        Err(AppError::field(
            "estimate_minutes",
            "Use a number of minutes from 0 to 600000.",
        ))
    }
}

/// Trims a comment; 1 to 20 000 characters remain.
pub fn comment_body(raw: &str) -> Result<String, AppError> {
    no_control_characters("body", raw)?;
    let trimmed = raw.trim();
    if (1..=COMMENT_MAX_CHARS).contains(&trimmed.chars().count()) {
        Ok(trimmed.to_owned())
    } else {
        Err(AppError::field(
            "body",
            "Write a comment of 1 to 20000 characters.",
        ))
    }
}

/// Longest note of a time entry in characters (the `time_entries` CHECK of `0003_work.sql`).
pub const ENTRY_NOTE_MAX_CHARS: usize = 2_000;

/// Most minutes of one entry: one day (milestone M2, rule Manual entries).
pub const ENTRY_MAX_MINUTES: i64 = 1_440;

/// Checks a note of a time entry: it is kept as written, and at most 2 000 characters long.
pub fn entry_note(raw: &str) -> Result<String, AppError> {
    no_control_characters("note", raw)?;
    if raw.chars().count() <= ENTRY_NOTE_MAX_CHARS {
        Ok(raw.to_owned())
    } else {
        Err(AppError::field("note", "Use at most 2000 characters."))
    }
}

/// Checks the minutes of a time entry: 1 to 1 440.
pub fn entry_minutes(minutes: i64) -> Result<i64, AppError> {
    if (1..=ENTRY_MAX_MINUTES).contains(&minutes) {
        Ok(minutes)
    } else {
        Err(AppError::field(
            "minutes",
            "Use a number of minutes from 1 to 1440.",
        ))
    }
}

/// Reads a start time written `HH:MM` on a 24-hour clock. Any other text is a validation error on `start_time`.
pub fn time_of_day(raw: &str) -> Result<NaiveTime, AppError> {
    let digits = |part: &str| part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit());
    let time = raw
        .split_once(':')
        .filter(|(hour, minute)| digits(hour) && digits(minute))
        .and_then(|(hour, minute)| {
            NaiveTime::from_hms_opt(hour.parse().ok()?, minute.parse().ok()?, 0)
        });
    time.ok_or_else(|| {
        AppError::field(
            "start_time",
            "Use a start time as HH:MM on a 24-hour clock, for example 09:30.",
        )
    })
}

/// Longest ticket title in characters (the `tickets` CHECK of `0005_tickets.sql`).
pub const TICKET_TITLE_MAX_CHARS: usize = 200;

/// Longest ticket description in characters (the CHECK).
pub const TICKET_DESCRIPTION_MAX_CHARS: usize = 50_000;

/// Longest steps, expected or actual behaviour of a ticket in characters (the CHECK).
pub const TICKET_STEP_MAX_CHARS: usize = 20_000;

/// Longest environment of a ticket in characters (the CHECK).
pub const TICKET_ENVIRONMENT_MAX_CHARS: usize = 5_000;

/// Longest body of a ticket message in characters, after trimming (the CHECK of `ticket_messages`).
pub const MESSAGE_MAX_CHARS: usize = 20_000;

/// Trims a ticket title; 1 to 200 characters remain. The stored text is the trimmed one, so the table's CHECK holds.
pub fn ticket_title(raw: &str) -> Result<String, AppError> {
    no_control_characters("title", raw)?;
    let trimmed = raw.trim();
    if (1..=TICKET_TITLE_MAX_CHARS).contains(&trimmed.chars().count()) {
        Ok(trimmed.to_owned())
    } else {
        Err(AppError::field(
            "title",
            "Use a title of 1 to 200 characters.",
        ))
    }
}

/// Trims a ticket description; 1 to 50 000 characters remain. The text is stored trimmed, as the CHECK counts it.
pub fn ticket_description(raw: &str) -> Result<String, AppError> {
    no_control_characters("description", raw)?;
    let trimmed = raw.trim();
    if (1..=TICKET_DESCRIPTION_MAX_CHARS).contains(&trimmed.chars().count()) {
        Ok(trimmed.to_owned())
    } else {
        Err(AppError::field(
            "description",
            "Use a description of 1 to 50000 characters.",
        ))
    }
}

/// Trims one of the optional text fields of a ticket (the steps, the expected and actual behaviour, the environment) and
/// checks its length against `max`. An empty text is allowed.
pub fn ticket_text(field: &str, raw: &str, max: usize) -> Result<String, AppError> {
    no_control_characters(field, raw)?;
    let trimmed = raw.trim();
    if trimmed.chars().count() <= max {
        Ok(trimmed.to_owned())
    } else {
        Err(AppError::field(
            field,
            &format!("Use at most {max} characters."),
        ))
    }
}

/// Trims the body of a ticket message; 1 to 20 000 characters remain.
pub fn message_body(raw: &str) -> Result<String, AppError> {
    no_control_characters("body", raw)?;
    let trimmed = raw.trim();
    if (1..=MESSAGE_MAX_CHARS).contains(&trimmed.chars().count()) {
        Ok(trimmed.to_owned())
    } else {
        Err(AppError::field(
            "body",
            "Write a message of 1 to 20000 characters.",
        ))
    }
}

/// Shortest and longest client slug in characters (`^[a-z0-9][a-z0-9-]{1,48}$`, the check of `0001`/`0002` migrations).
const SLUG_MIN_CHARS: usize = 2;
const SLUG_MAX_CHARS: usize = 49;

const SLUG_MESSAGE: &str = "Use 2 to 49 characters: lowercase letters, digits and hyphens, starting with a letter or digit.";

/// Trims and lowercases a client slug, then checks it against the rule of the `clients` table.
pub fn slug(raw: &str) -> Result<String, AppError> {
    let slug = raw.trim().to_lowercase();
    let length = slug.chars().count();
    let first_ok = slug
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit());
    let rest_ok = slug
        .chars()
        .skip(1)
        .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-');
    if (SLUG_MIN_CHARS..=SLUG_MAX_CHARS).contains(&length) && first_ok && rest_ok {
        Ok(slug)
    } else {
        Err(AppError::field("slug", SLUG_MESSAGE))
    }
}

/// The slug of a client that was not given one: the lowercase letters and digits of its name, every other run of
/// characters turned into one hyphen, and the result cut to 49 characters. A name that leaves no valid slug is refused.
pub fn slug_from_name(name: &str) -> Result<String, AppError> {
    let mut derived = String::new();
    for ch in name.to_lowercase().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            derived.push(ch);
        } else if !derived.ends_with('-') {
            derived.push('-');
        }
    }
    let cut: String = derived
        .trim_matches('-')
        .chars()
        .take(SLUG_MAX_CHARS)
        .collect();
    slug(cut.trim_end_matches('-')).map_err(|_| {
        AppError::field(
            "slug",
            "Give the client a slug: lowercase letters, digits and hyphens.",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_provider_key_has_between_sixteen_and_512_printable_characters() {
        // Fifteen characters are refused now, sixteen are the shortest key (milestone M5-0S, item 4).
        let fifteen = "k".repeat(15);
        let sixteen = "k".repeat(16);
        let longest = "k".repeat(512);
        assert_eq!(api_key(&fifteen).map_err(field_of).unwrap_err(), "api_key");
        assert_eq!(api_key(&sixteen).expect("sixteen characters"), sixteen);
        assert_eq!(api_key(&longest).expect("512 characters"), longest);
        assert_eq!(
            api_key(&"k".repeat(513)).map_err(field_of).unwrap_err(),
            "api_key"
        );
        assert_eq!(
            api_key(&format!("  {sixteen}  ")).expect("trimmed"),
            sixteen,
            "the key is trimmed before it is counted"
        );
    }

    fn field_of(err: AppError) -> String {
        match err {
            AppError::Validation(fields) => fields.keys().cloned().collect::<Vec<_>>().join(","),
            other => format!("not a validation error: {other}"),
        }
    }

    #[test]
    fn emails_must_have_a_local_part_and_a_dotted_domain() {
        assert_eq!(email("  ana@acme.test ").expect("valid"), "ana@acme.test");
        assert_eq!(field_of(email("ana").unwrap_err()), "email");
        assert_eq!(field_of(email("@acme.test").unwrap_err()), "email");
        assert_eq!(field_of(email("ana@acme").unwrap_err()), "email");
        assert_eq!(field_of(email("ana@acme.").unwrap_err()), "email");
        assert_eq!(field_of(email("ana@@acme.test").unwrap_err()), "email");
        assert_eq!(field_of(email("an a@acme.test").unwrap_err()), "email");
    }

    #[test]
    fn emails_are_ascii_so_that_each_address_has_one_spelling_for_the_limiter() {
        assert_eq!(email("ANI@acme.test").expect("valid"), "ANI@acme.test");
        // U+0130 lowercases to two characters in Rust, so it would get a counter of its own.
        assert_eq!(field_of(email("ANİ@acme.test").unwrap_err()), "email");
        assert_eq!(field_of(email("josé@acme.test").unwrap_err()), "email");
    }

    #[test]
    fn names_are_trimmed_and_limited() {
        assert_eq!(name("  Ana Mora ").expect("valid"), "Ana Mora");
        assert_eq!(field_of(name("   ").unwrap_err()), "name");
        assert!(name(&"a".repeat(NAME_MAX_CHARS)).is_ok());
        assert_eq!(
            field_of(name(&"a".repeat(NAME_MAX_CHARS + 1)).unwrap_err()),
            "name"
        );
    }

    #[test]
    fn passwords_need_ten_to_two_hundred_characters() {
        assert!(new_password("password", "ten chars!", "ana@acme.test").is_ok());
        assert_eq!(
            field_of(new_password("password", "short", "ana@acme.test").unwrap_err()),
            "password"
        );
        assert!(new_password("password", &"x".repeat(200), "ana@acme.test").is_ok());
        assert_eq!(
            field_of(new_password("new_password", &"x".repeat(201), "ana@acme.test").unwrap_err()),
            "new_password"
        );
    }

    #[test]
    fn a_password_equal_to_the_email_is_refused_whatever_the_case() {
        assert_eq!(
            field_of(new_password("password", "ANA@acme.test", "ana@acme.test").unwrap_err()),
            "password"
        );
    }

    #[test]
    fn time_zones_must_be_iana_names() {
        assert_eq!(
            timezone("America/Costa_Rica").expect("valid").name(),
            "America/Costa_Rica"
        );
        assert_eq!(field_of(timezone("Mars/Olympus").unwrap_err()), "timezone");
    }

    #[test]
    fn token_names_and_lifetimes_have_their_limits() {
        assert_eq!(token_name(" laptop ").expect("valid"), "laptop");
        assert_eq!(field_of(token_name("").unwrap_err()), "name");
        assert_eq!(token_days(None).expect("default"), 90);
        assert_eq!(token_days(Some(1)).expect("valid"), 1);
        assert_eq!(token_days(Some(365)).expect("valid"), 365);
        assert_eq!(
            field_of(token_days(Some(0)).unwrap_err()),
            "expires_in_days"
        );
        assert_eq!(
            field_of(token_days(Some(366)).unwrap_err()),
            "expires_in_days"
        );
    }

    #[test]
    fn client_slugs_are_lowercased_and_follow_the_table_rule() {
        assert_eq!(slug(" Acme-Labs ").expect("valid"), "acme-labs");
        assert_eq!(slug("a1").expect("valid"), "a1");
        assert_eq!(field_of(slug("a").unwrap_err()), "slug");
        assert_eq!(field_of(slug("-acme").unwrap_err()), "slug");
        assert_eq!(field_of(slug("acme_labs").unwrap_err()), "slug");
        assert_eq!(field_of(slug("acme labs").unwrap_err()), "slug");
        assert!(slug(&format!("a{}", "b".repeat(48))).is_ok());
        assert_eq!(field_of(slug(&"b".repeat(50)).unwrap_err()), "slug");
    }

    #[test]
    fn ticket_texts_are_trimmed_and_their_limits_match_the_tables() {
        assert_eq!(
            ticket_title("  Login fails ").expect("valid"),
            "Login fails"
        );
        assert_eq!(field_of(ticket_title(" \n ").unwrap_err()), "title");
        assert!(ticket_title(&"a".repeat(TICKET_TITLE_MAX_CHARS)).is_ok());
        assert_eq!(
            field_of(ticket_title(&"a".repeat(TICKET_TITLE_MAX_CHARS + 1)).unwrap_err()),
            "title"
        );
        // The stored text is the trimmed one, so the trailing newlines of a full description do not count against the table.
        let padded = format!("{}\n\n", "d".repeat(TICKET_DESCRIPTION_MAX_CHARS));
        assert_eq!(
            ticket_description(&padded).expect("valid").chars().count(),
            TICKET_DESCRIPTION_MAX_CHARS
        );
        assert_eq!(
            field_of(ticket_description("  ").unwrap_err()),
            "description"
        );
        assert_eq!(
            ticket_text("environment", "  Linux  ", TICKET_ENVIRONMENT_MAX_CHARS).expect("valid"),
            "Linux"
        );
        assert_eq!(
            ticket_text("environment", "", TICKET_ENVIRONMENT_MAX_CHARS).expect("valid"),
            ""
        );
        assert_eq!(
            field_of(
                ticket_text(
                    "environment",
                    &"e".repeat(TICKET_ENVIRONMENT_MAX_CHARS + 1),
                    TICKET_ENVIRONMENT_MAX_CHARS
                )
                .unwrap_err()
            ),
            "environment"
        );
        assert_eq!(message_body(" hi ").expect("valid"), "hi");
        assert_eq!(field_of(message_body("  ").unwrap_err()), "body");
        assert_eq!(
            field_of(message_body(&"m".repeat(MESSAGE_MAX_CHARS + 1)).unwrap_err()),
            "body"
        );
    }

    #[test]
    fn a_missing_slug_is_derived_from_the_name() {
        assert_eq!(slug_from_name("Acme").expect("valid"), "acme");
        assert_eq!(
            slug_from_name("  --Initech & Sons!! ").expect("valid"),
            "initech-sons"
        );
        assert!(
            slug_from_name(&"Long Name ".repeat(10))
                .expect("valid")
                .len()
                <= 49
        );
        assert_eq!(field_of(slug_from_name("Ñ").unwrap_err()), "slug");
        assert_eq!(field_of(slug_from_name("A").unwrap_err()), "slug");
    }

    #[test]
    fn control_characters_are_refused_but_tabs_and_line_breaks_are_text() {
        assert!(no_control_characters("body", "a\tb\nc\r\nd").is_ok());
        assert!(no_control_characters("body", "").is_ok());
        for bad in ["a\0b", "a\u{1b}b", "a\u{7f}b", "a\u{9b}b"] {
            assert_eq!(
                field_of(no_control_characters("body", bad).unwrap_err()),
                "body",
                "{bad:?} is a control character"
            );
        }
        // The validators that hold free text refuse them on their own field.
        assert_eq!(field_of(name("Ana\0").unwrap_err()), "name");
        assert_eq!(field_of(task_title("T\u{1}").unwrap_err()), "title");
        assert_eq!(
            field_of(
                ticket_text("environment", "Linux\u{7f}", TICKET_ENVIRONMENT_MAX_CHARS)
                    .unwrap_err()
            ),
            "environment"
        );
        assert_eq!(field_of(message_body("Hi\0").unwrap_err()), "body");
        assert_eq!(field_of(entry_note("Note\u{0}").unwrap_err()), "note");
        assert_eq!(field_of(token_name("Laptop\0").unwrap_err()), "name");
    }

    #[test]
    fn a_text_without_its_control_characters_keeps_tabs_and_line_breaks() {
        assert_eq!(
            without_control_characters("claude\0-code\u{7}\tline\nend\r"),
            "claude-code\tline\nend\r"
        );
        assert_eq!(without_control_characters("\u{0}\u{1b}"), "");
        assert!(!has_control_character(&without_control_characters(
            "a\0b\u{9b}c"
        )));
    }
}
