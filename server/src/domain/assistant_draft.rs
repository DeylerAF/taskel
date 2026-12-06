//! The ticket draft of the ticket assistant (milestone M6-A, docs/milestones/M6-assistant.md, "Rules of the assistant"). The draft holds
//! the fields of the ticket form as the assistant has them: the model writes them with its one tool, the client edits them by hand,
//! and a ticket is made from them only by the form's own button. Every value is checked with the rules of ticket creation
//! (`domain::validation`, `domain::tickets`), so a draft holds nothing the form would refuse. An empty text is an empty field, and
//! a draft may lack any field until the user has written it.
//!
//! A call of the tool is applied field by field ([`apply`], milestone M6, "Live check, 2026-11-15"): a valid field is written, a
//! refused one is named with its reason and keeps its value, and JSON `null`, the text `null` or a blank choice leaves a field as it
//! is. The form's own draft is checked as a whole ([`check`]): one refused field refuses the request.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use sqlx::PgConnection;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    assistant::prompt::FIELD_NAMES,
    domain::{
        projects,
        tickets::{TicketKind, TicketPriority},
        validation::{self, TICKET_ENVIRONMENT_MAX_CHARS, TICKET_STEP_MAX_CHARS},
    },
    error::AppError,
};

/// The message of a project that is not one of the client's active projects. It is the message of `tickets::active_project`.
const PROJECT_MESSAGE: &str = "Choose an active project of this client.";

/// The message of a project text that does not follow the rule of a key (the form's own message as well).
const PROJECT_KEY_MESSAGE: &str = "Use the key of a project, such as ACM.";

/// The message of a `kind` that is not one of its choices.
const KIND_MESSAGE: &str = "Use bug, improvement or question, or JSON null to leave it as it is.";

/// The message of a `priority` that is not one of its choices.
const PRIORITY_MESSAGE: &str =
    "Use low, medium, high or urgent, or JSON null to leave it as it is.";

/// The message of a value that is not a text: a number, a boolean, a list or an object.
const NOT_TEXT_MESSAGE: &str = "Send a text, or JSON null to leave the field as it is.";

/// The message of a key of a call that the schema does not name.
const UNKNOWN_FIELD_MESSAGE: &str =
    "Not a field of the draft: the tool takes only the fields of its schema.";

/// Most characters of a key of a call that the schema does not name that the answer repeats.
const KEY_ECHO_CHARS: usize = 40;

/// The fields of a ticket draft. The form sends and reads every one of them, `null` when it is empty. The names are the ones of the
/// tool's input and of the ticket API.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct AssistantDraft {
    pub kind: Option<TicketKind>,
    pub priority: Option<TicketPriority>,
    /// The key of a project of the client, such as ACM.
    pub project: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub steps_to_reproduce: Option<String>,
    pub expected_behavior: Option<String>,
    pub actual_behavior: Option<String>,
    pub environment: Option<String>,
}

impl AssistantDraft {
    /// The draft as the JSON that the model reads and the database stores: every field, `null` when it is empty.
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// The names of the fields that differ between `before` and `self`, in the order of the form.
    pub fn changed_from(&self, before: &Self) -> Vec<&'static str> {
        let now = self.to_json();
        let then = before.to_json();
        FIELD_NAMES
            .iter()
            .copied()
            .filter(|name| now.get(*name) != then.get(*name))
            .collect()
    }

    /// What the draft still lacks, as the names of its fields: the required ones (a kind, a title and a description), and for a bug
    /// the ones a developer needs to reproduce it (the steps, what was expected, what happened and the environment).
    pub fn missing(&self) -> (Vec<&'static str>, Vec<&'static str>) {
        let mut required = Vec::new();
        if self.kind.is_none() {
            required.push("kind");
        }
        if self.title.is_none() {
            required.push("title");
        }
        if self.description.is_none() {
            required.push("description");
        }
        let mut recommended = Vec::new();
        if self.kind == Some(TicketKind::Bug) {
            if self.steps_to_reproduce.is_none() {
                recommended.push("steps_to_reproduce");
            }
            if self.expected_behavior.is_none() {
                recommended.push("expected_behavior");
            }
            if self.actual_behavior.is_none() {
                recommended.push("actual_behavior");
            }
            if self.environment.is_none() {
                recommended.push("environment");
            }
        }
        (required, recommended)
    }
}

/// Checks the text fields and the project key of a draft with the ticket rules, without the database. A text that is empty after
/// trimming is an empty field. Every refused field is in the error, so the form and the model see all of them at once.
pub fn check_values(draft: AssistantDraft) -> Result<AssistantDraft, AppError> {
    let mut fields = BTreeMap::new();
    let title = text(&mut fields, "title", draft.title);
    let description = text(&mut fields, "description", draft.description);
    let steps_to_reproduce = text(&mut fields, "steps_to_reproduce", draft.steps_to_reproduce);
    let expected_behavior = text(&mut fields, "expected_behavior", draft.expected_behavior);
    let actual_behavior = text(&mut fields, "actual_behavior", draft.actual_behavior);
    let environment = text(&mut fields, "environment", draft.environment);
    let project = match draft.project.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) => match projects::normalise_key(raw) {
            Ok(key) => Some(key),
            Err(_) => {
                fields.insert("project".to_owned(), PROJECT_KEY_MESSAGE.to_owned());
                None
            }
        },
    };
    if !fields.is_empty() {
        return Err(AppError::Validation(fields));
    }
    Ok(AssistantDraft {
        kind: draft.kind,
        priority: draft.priority,
        project,
        title,
        description,
        steps_to_reproduce,
        expected_behavior,
        actual_behavior,
        environment,
    })
}

/// One text field of the form's draft: a refusal is recorded under the field's name, and the field is then empty.
fn text(fields: &mut BTreeMap<String, String>, name: &str, raw: Option<String>) -> Option<String> {
    let raw = raw?;
    match checked_text(name, &raw) {
        Ok(value) => value,
        Err(AppError::Validation(found)) => {
            fields.extend(found);
            None
        }
        Err(_) => {
            fields.insert(name.to_owned(), "Check this field.".to_owned());
            None
        }
    }
}

/// Checks a whole draft: its values with [`check_values`], and its project as an active project of `client_id` (`validation` on
/// `project`, the message of `tickets::active_project`). A project of another client, an archived one and an unknown key give the
/// same answer, so a client cannot learn which projects exist.
pub async fn check(
    conn: &mut PgConnection,
    client_id: Uuid,
    draft: AssistantDraft,
) -> Result<AssistantDraft, AppError> {
    let draft = check_values(draft)?;
    if let Some(key) = draft.project.as_deref() {
        let active = is_active_project(conn, client_id, key).await?;
        if !active {
            return Err(AppError::field("project", PROJECT_MESSAGE));
        }
    }
    Ok(draft)
}

/// What one call of the tool does to a draft: the draft after the call, the fields whose value changed (in the order of the form), the
/// fields the call refused with the reason of each, and how many of the call's fields were written (a field that is written with the
/// value it already has counts).
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    pub draft: AssistantDraft,
    pub changed: Vec<&'static str>,
    pub refused: BTreeMap<String, String>,
    pub written: usize,
}

/// Applies one call of the tool to `current`, field by field (milestone M6, "Live check, 2026-11-15"). Each field of the call is checked
/// with the rule of its own field: a valid one is written (a blank text clears a text field), and a refused one is named in `refused`
/// with its reason and keeps its value. JSON `null`, the text `null` in any case, and a blank choice leave a field as it is. A key that
/// the schema does not name is refused too. Only the database can fail the call as a whole.
pub async fn apply(
    conn: &mut PgConnection,
    client_id: Uuid,
    current: &AssistantDraft,
    input: &Map<String, Value>,
) -> Result<Applied, AppError> {
    let mut next = current.clone();
    let mut refused = BTreeMap::new();
    let mut written = 0;
    for key in input
        .keys()
        .filter(|key| !FIELD_NAMES.contains(&key.as_str()))
    {
        let echoed: String = key.chars().take(KEY_ECHO_CHARS).collect();
        refused.insert(echoed, UNKNOWN_FIELD_MESSAGE.to_owned());
    }
    for name in FIELD_NAMES {
        match ask(name, input.get(name)) {
            Ask::Keep => {}
            Ask::NotText => {
                refused.insert(name.to_owned(), NOT_TEXT_MESSAGE.to_owned());
            }
            Ask::Text(text) => match set(conn, client_id, &mut next, name, text).await {
                Ok(()) => written += 1,
                Err(AppError::Validation(found)) => refused.extend(found),
                Err(other) => return Err(other),
            },
        }
    }
    let changed = next.changed_from(current);
    Ok(Applied {
        draft: next,
        changed,
        refused,
        written,
    })
}

/// What the value of one field of a call asks for, before any rule is checked.
#[derive(Debug, PartialEq, Eq)]
enum Ask<'a> {
    /// The field stays as it is.
    Keep,
    /// A text to check. A blank text clears a text field.
    Text(&'a str),
    /// A value that is not a text: every field refuses it.
    NotText,
}

/// What the call's value for `name` asks for. JSON `null` (or no value at all), the text `null` in any case with spaces around it, and a
/// blank choice leave the field as it is, as JSON `null` does.
fn ask<'a>(name: &str, value: Option<&'a Value>) -> Ask<'a> {
    match value {
        None | Some(Value::Null) => Ask::Keep,
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.eq_ignore_ascii_case("null") || (is_choice(name) && trimmed.is_empty()) {
                Ask::Keep
            } else {
                Ask::Text(text.as_str())
            }
        }
        Some(_) => Ask::NotText,
    }
}

/// The fields whose value is a choice. A blank text in one of them leaves the field as it is.
fn is_choice(name: &str) -> bool {
    matches!(name, "kind" | "priority" | "project")
}

/// Checks one text of a call with the rule of its field and writes the value into `next`. A refusal comes back as the validation error of
/// its field, which [`apply`] names.
async fn set(
    conn: &mut PgConnection,
    client_id: Uuid,
    next: &mut AssistantDraft,
    name: &str,
    text: &str,
) -> Result<(), AppError> {
    match name {
        "kind" => next.kind = Some(choice(name, text, KIND_MESSAGE)?),
        "priority" => next.priority = Some(choice(name, text, PRIORITY_MESSAGE)?),
        "project" => next.project = Some(active_key(conn, client_id, text).await?),
        "title" => next.title = checked_text(name, text)?,
        "description" => next.description = checked_text(name, text)?,
        "steps_to_reproduce" => next.steps_to_reproduce = checked_text(name, text)?,
        "expected_behavior" => next.expected_behavior = checked_text(name, text)?,
        "actual_behavior" => next.actual_behavior = checked_text(name, text)?,
        "environment" => next.environment = checked_text(name, text)?,
        other => {
            return Err(AppError::Internal(format!(
                "{other} is not a field of the draft"
            )));
        }
    }
    Ok(())
}

/// A choice of the draft, read from its text as the tool's schema spells it (`bug`, `low` and so on). Any other text is refused with
/// `message` under the name of its field.
fn choice<T: DeserializeOwned>(name: &str, text: &str, message: &str) -> Result<T, AppError> {
    serde_json::from_value(Value::String(text.trim().to_owned()))
        .map_err(|_| AppError::field(name, message))
}

/// The key of one of the client's active projects, from the text of a call: the rule of a key first, then the project's state.
async fn active_key(
    conn: &mut PgConnection,
    client_id: Uuid,
    text: &str,
) -> Result<String, AppError> {
    let key = projects::normalise_key(text)
        .map_err(|_| AppError::field("project", PROJECT_KEY_MESSAGE))?;
    let active = is_active_project(conn, client_id, &key).await?;
    if !active {
        return Err(AppError::field("project", PROJECT_MESSAGE));
    }
    Ok(key)
}

/// Whether `key` is an active project of `client_id`. A project of another client, an archived one and an unknown key are not.
async fn is_active_project(
    conn: &mut PgConnection,
    client_id: Uuid,
    key: &str,
) -> Result<bool, AppError> {
    let archived: Option<bool> =
        sqlx::query_scalar("SELECT is_archived FROM projects WHERE key = $1 AND client_id = $2")
            .bind(key)
            .bind(client_id)
            .fetch_optional(conn)
            .await?;
    Ok(archived == Some(false))
}

/// One text field of a draft with the rule of its field. A blank text is an empty field (`None`); any other text is trimmed and checked
/// with `validation`, which names the field when it refuses the text.
fn checked_text(name: &str, raw: &str) -> Result<Option<String>, AppError> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    let value = match name {
        "title" => validation::ticket_title(raw)?,
        "description" => validation::ticket_description(raw)?,
        "environment" => validation::ticket_text(name, raw, TICKET_ENVIRONMENT_MAX_CHARS)?,
        "steps_to_reproduce" | "expected_behavior" | "actual_behavior" => {
            validation::ticket_text(name, raw, TICKET_STEP_MAX_CHARS)?
        }
        other => {
            return Err(AppError::Internal(format!(
                "{other} is not a text field of the draft"
            )));
        }
    };
    Ok(Some(value))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn draft(title: &str) -> AssistantDraft {
        AssistantDraft {
            title: Some(title.to_owned()),
            ..AssistantDraft::default()
        }
    }

    #[test]
    fn empty_texts_are_empty_fields_and_values_are_trimmed() {
        let checked = check_values(AssistantDraft {
            title: Some("   ".to_owned()),
            description: Some("  The export fails.  ".to_owned()),
            project: Some(" acm ".to_owned()),
            ..AssistantDraft::default()
        })
        .expect("the values are valid");
        assert_eq!(checked.title, None, "a blank title is an empty field");
        assert_eq!(
            checked.description.as_deref(),
            Some("The export fails."),
            "the text is trimmed"
        );
        assert_eq!(
            checked.project.as_deref(),
            Some("ACM"),
            "the key is uppercased"
        );
    }

    #[test]
    fn every_refused_field_is_named_at_once() {
        let err = check_values(AssistantDraft {
            title: Some("bad\u{0}title".to_owned()),
            steps_to_reproduce: Some("x".repeat(TICKET_STEP_MAX_CHARS + 1)),
            environment: Some("ok".to_owned()),
            project: Some("not a key".to_owned()),
            ..AssistantDraft::default()
        })
        .expect_err("three fields are refused");
        match err {
            AppError::Validation(fields) => {
                let names: Vec<&str> = fields.keys().map(String::as_str).collect();
                assert_eq!(names, ["project", "steps_to_reproduce", "title"]);
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn the_title_has_the_ticket_limit() {
        assert!(check_values(draft(&"t".repeat(200))).is_ok());
        assert!(check_values(draft(&"t".repeat(201))).is_err());
    }

    #[test]
    fn a_draft_lacks_the_required_fields_and_a_bug_its_report_fields() {
        let empty = AssistantDraft::default();
        assert_eq!(
            empty.missing(),
            (vec!["kind", "title", "description"], vec![])
        );

        let bug = AssistantDraft {
            kind: Some(TicketKind::Bug),
            title: Some("Export".to_owned()),
            description: Some("It fails.".to_owned()),
            steps_to_reproduce: Some("Open it.".to_owned()),
            ..AssistantDraft::default()
        };
        assert_eq!(
            bug.missing(),
            (
                vec![],
                vec!["expected_behavior", "actual_behavior", "environment"]
            )
        );

        let question = AssistantDraft {
            kind: Some(TicketKind::Question),
            ..bug
        };
        assert_eq!(
            question.missing(),
            (vec![], vec![]),
            "a question asks for no report"
        );
    }

    #[test]
    fn a_change_names_the_fields_that_differ_in_form_order() {
        let before = draft("Old");
        let after = AssistantDraft {
            title: Some("New".to_owned()),
            priority: Some(TicketPriority::High),
            ..before.clone()
        };
        assert_eq!(after.changed_from(&before), ["priority", "title"]);
        assert!(before.changed_from(&before).is_empty());
    }

    #[test]
    fn the_text_null_and_a_blank_choice_leave_a_field_as_json_null_does() {
        let spelled = json!(" NuLL ");
        assert_eq!(ask("project", Some(&spelled)), Ask::Keep);
        assert_eq!(ask("environment", Some(&spelled)), Ask::Keep);
        assert_eq!(ask("title", Some(&json!(null))), Ask::Keep);
        assert_eq!(
            ask("title", None),
            Ask::Keep,
            "a field the call omits stays"
        );

        let blank = json!("  ");
        assert_eq!(ask("kind", Some(&blank)), Ask::Keep, "a blank choice");
        assert_eq!(ask("priority", Some(&blank)), Ask::Keep, "a blank choice");
        assert_eq!(
            ask("title", Some(&blank)),
            Ask::Text("  "),
            "a blank text clears a text field, so it is not kept"
        );

        let word = json!("nulls");
        assert_eq!(
            ask("environment", Some(&word)),
            Ask::Text("nulls"),
            "only the word null leaves a field"
        );
        assert_eq!(ask("title", Some(&json!(5))), Ask::NotText);
    }

    #[test]
    fn a_choice_is_read_as_the_schema_spells_it_and_a_refusal_names_its_field() {
        assert_eq!(
            choice::<TicketKind>("kind", " bug ", KIND_MESSAGE).ok(),
            Some(TicketKind::Bug)
        );
        assert!(
            choice::<TicketKind>("kind", "Bug", KIND_MESSAGE).is_err(),
            "the schema's spelling only"
        );
        assert_eq!(
            choice::<TicketPriority>("priority", "urgent", PRIORITY_MESSAGE).ok(),
            Some(TicketPriority::Urgent)
        );
        match choice::<TicketPriority>("priority", "soon", PRIORITY_MESSAGE) {
            Err(AppError::Validation(fields)) => {
                assert_eq!(fields["priority"], PRIORITY_MESSAGE);
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn a_text_field_is_checked_with_the_rule_of_its_field() {
        assert_eq!(
            checked_text("title", "  Export  ").ok(),
            Some(Some("Export".to_owned()))
        );
        assert_eq!(
            checked_text("title", " ").ok(),
            Some(None),
            "a blank text is an empty field"
        );
        assert!(checked_text("title", &"t".repeat(201)).is_err());
        assert!(
            checked_text("environment", &"e".repeat(TICKET_ENVIRONMENT_MAX_CHARS + 1)).is_err()
        );
        assert!(checked_text("expected_behavior", &"e".repeat(TICKET_STEP_MAX_CHARS)).is_ok());
    }

    #[test]
    fn the_json_of_a_draft_has_every_field() {
        let json = AssistantDraft::default().to_json();
        for name in FIELD_NAMES {
            assert!(json.get(name).is_some(), "{name} is in the JSON");
        }
    }
}
