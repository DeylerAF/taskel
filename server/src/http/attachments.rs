//! The attachment endpoints of milestone M3-B (SPEC section 3): the upload on its own route with a larger body limit, and the
//! download. The handlers read the request and call `domain::attachments`, which decides what the caller may do.

use std::fmt::Write as _;

use axum::{
    Json, Router,
    body::Body,
    extract::{
        DefaultBodyLimit, Multipart, Path, State,
        multipart::{Field, MultipartRejection},
    },
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use chrono::Utc;
use uuid::Uuid;

use crate::{
    AppState,
    actor::Actor,
    domain::attachments::{self, AttachmentAnswer, Download, MAX_FILE_BYTES, UploadedFile},
    error::AppError,
    http::{
        count_client_write,
        extract::{body_error, resource_id},
    },
    state::TransferSlot,
};

/// The body limit of the upload route: a file of 10 MiB and the multipart framing around it. Every other route keeps the
/// general limit of 2 MB (SPEC section 3).
pub const UPLOAD_LIMIT_BYTES: usize = 11 * 1024 * 1024;

/// The upload route with its own body limit. `build_app` merges it after the general limit, so that limit does not apply to it.
/// The limit is the extractor's (`DefaultBodyLimit`), because axum turns a body over that limit into `413` in every case, also
/// when the request has no Content-Length.
pub fn upload_router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/tickets/{key}/attachments", post(upload))
        .layer(DefaultBodyLimit::max(UPLOAD_LIMIT_BYTES))
}

/// `POST /tickets/{key}/attachments`: one file in the multipart field `file`, and optionally the message it hangs on in the
/// text field `message_id`. Answers 201 with the attachment as the caller may see it.
pub async fn upload(
    State(state): State<AppState>,
    actor: Actor,
    Path(key): Path<String>,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<(StatusCode, Json<AttachmentAnswer>), AppError> {
    count_client_write(&state, &actor)?;
    // The ticket and the caller are checked before a slot is taken and before the file is read (milestone M4-0S, item 4).
    attachments::ensure_upload_target(&state.db, &actor, &key).await?;
    let _slot = transfer_slot(&state, &actor)?;
    let multipart =
        multipart.map_err(|rejection| body_error(rejection.into_response().status()))?;
    // The whole body has to arrive within the deadline, so that a body which stops cannot hold the slot for ever (milestone M4
    // security review, finding 1).
    let (file, message_id) = tokio::time::timeout(state.upload_body_timeout, read_parts(multipart))
        .await
        .map_err(|_| AppError::field("file", "The upload took too long. Send the file again."))??;
    let answer = attachments::upload(
        &state.db,
        &state.config.data_dir,
        &actor,
        &key,
        message_id,
        file,
        Utc::now(),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(answer)))
}

/// Reads the parts of an upload: the file (one at most) and the message id (one at most). Any other part is `validation`.
async fn read_parts(
    mut multipart: Multipart,
) -> Result<(Option<UploadedFile>, Option<Uuid>), AppError> {
    let mut file = None;
    let mut message_id = None;
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|err| body_error(err.status()))?
    {
        let name = field.name().map(str::to_owned);
        match name.as_deref() {
            Some("file") => {
                if file.is_some() {
                    return Err(AppError::field("file", "Send one file per request."));
                }
                file = Some(read_file(field).await?);
            }
            Some("message_id") => {
                if message_id.is_some() {
                    return Err(AppError::field("message_id", "Send one message id."));
                }
                let text = field.text().await.map_err(|err| body_error(err.status()))?;
                let id = text.trim().parse::<Uuid>().map_err(|_| {
                    AppError::field("message_id", "Choose a message of this ticket.")
                })?;
                message_id = Some(id);
            }
            _ => {
                return Err(AppError::field(
                    "form",
                    "Send the file in the field file and the message in the field message_id.",
                ));
            }
        }
    }
    Ok((file, message_id))
}

/// A slot for one transfer of a file of `actor` (milestone M4-0S, item 4; milestone M4 security review, finding 1). The slots
/// are shared by the whole process, and each user has a share of them. A request that finds none answers `rate_limited` with
/// `Retry-After: 1` and waits for nothing; the slot is held until the handler returns.
fn transfer_slot(state: &AppState, actor: &Actor) -> Result<TransferSlot, AppError> {
    state
        .take_transfer_slot(actor.user_id)
        .ok_or(AppError::RateLimited {
            retry_after_secs: 1,
        })
}

/// Reads the bytes of the `file` field. A file over the limit stops the read at once, so the server never holds more than the
/// limit of one file.
async fn read_file(mut field: Field<'_>) -> Result<UploadedFile, AppError> {
    let file_name = field.file_name().unwrap_or_default().to_owned();
    let mut bytes = Vec::new();
    while let Some(chunk) = field
        .chunk()
        .await
        .map_err(|err| body_error(err.status()))?
    {
        if bytes.len() + chunk.len() > MAX_FILE_BYTES {
            return Err(AppError::PayloadTooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(UploadedFile { file_name, bytes })
}

/// `GET /attachments/{id}`: the stored file. The answer is an attachment, never rendered by the browser, never cached, and
/// sandboxed (SPEC section 3, milestone M3 rules: Attachments).
pub async fn download(
    State(state): State<AppState>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let id = resource_id(&id)?;
    // The caller and the consent are checked before a slot is taken, so a refused request takes none (milestone M4 security
    // review, finding 1).
    let stored = attachments::authorize_download(&state.db, &actor, id).await?;
    let _slot = transfer_slot(&state, &actor)?;
    let file = attachments::read_download(&state.config.data_dir, stored).await?;
    file_response(file)
}

/// The answer that carries a stored file, with the headers of the milestone: `Content-Disposition: attachment`,
/// `nosniff`, `Content-Security-Policy: sandbox; default-src 'none'` and `Cache-Control: private, no-store`.
fn file_response(file: Download) -> Result<Response, AppError> {
    let disposition = content_disposition(&file.file_name);
    let mut response = Response::new(Body::from(file.bytes));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, header_value(&file.content_type)?);
    headers.insert(header::CONTENT_DISPOSITION, header_value(&disposition)?);
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox; default-src 'none'"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(response)
}

/// A header value made from stored text. Stored text is checked when it is written, so a value that is not valid is a bug.
fn header_value(text: &str) -> Result<HeaderValue, AppError> {
    HeaderValue::from_str(text)
        .map_err(|err| AppError::Internal(format!("a stored header is not valid: {err}")))
}

/// `attachment` with the file name twice (RFC 6266): an ASCII fallback inside quotes, and the UTF-8 name percent-encoded as
/// RFC 5987 says.
fn content_disposition(file_name: &str) -> String {
    let fallback: String = file_name
        .chars()
        .map(|c| {
            if c == ' ' || (c.is_ascii_graphic() && c != '"' && c != '\\') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut encoded = String::new();
    for byte in file_name.bytes() {
        if byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_name_is_quoted_and_encoded_in_the_disposition() {
        assert_eq!(
            content_disposition("shot.png"),
            "attachment; filename=\"shot.png\"; filename*=UTF-8''shot.png"
        );
        assert_eq!(
            content_disposition("say \"hi\".txt"),
            "attachment; filename=\"say _hi_.txt\"; filename*=UTF-8''say%20%22hi%22.txt"
        );
        assert_eq!(
            content_disposition("año.txt"),
            "attachment; filename=\"a_o.txt\"; filename*=UTF-8''a%C3%B1o.txt"
        );
    }

    #[test]
    fn a_disposition_is_always_a_valid_header_value() {
        for name in ["a\\b", "é€", "x\"y", "tab\tname", "%41"] {
            assert!(header_value(&content_disposition(name)).is_ok(), "{name:?}");
        }
    }
}
