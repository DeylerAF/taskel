//! Sends the deliveries of the webhooks (docs/webhooks.md; the rules and the SQL are in `domain::webhooks`). One task of the
//! server looks for due deliveries, sends each as a `POST` signed as Standard Webhooks says, and writes how it ended. A delivery is
//! sent at least once: the receiver knows a repeated one by its `webhook-id`.

use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{DateTime, Utc};
use futures_util::future::join_all;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::{Client, Url, header::CONTENT_TYPE, redirect::Policy};
use sha2::Sha256;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    AppError, AppState,
    assistant::providers::PublicNames,
    domain::webhooks::{
        self, DeliveryError, Due, Outcome, SECRET_PREFIX, address_allowed, is_private_origin,
    },
};

/// How long one attempt may take, from the connection to the status of the answer.
pub const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(10);

/// The pause between two looks for due deliveries when the last look found none.
const IDLE_PAUSE: Duration = Duration::from_secs(2);

/// The pause between two removals of old deliveries.
const PRUNE_PAUSE: chrono::Duration = chrono::Duration::hours(1);

/// The HTTP clients of the deliveries. Neither follows a redirect or takes a proxy from the environment. `public` refuses a name
/// that resolves inside this machine or its private networks; `private` serves only the origins the operator lists.
pub struct Sender {
    public: Client,
    private: Client,
}

impl Sender {
    /// Fails only when the TLS backend cannot start.
    pub fn new() -> Result<Self, reqwest::Error> {
        let builder = || {
            Client::builder()
                .redirect(Policy::none())
                .no_proxy()
                .timeout(ATTEMPT_TIMEOUT)
                .user_agent(concat!("taskel-server/", env!("CARGO_PKG_VERSION")))
        };
        Ok(Self {
            public: builder().dns_resolver(PublicNames).build()?,
            private: builder().build()?,
        })
    }

    async fn attempt(&self, state: &AppState, delivery: &Due, now: DateTime<Utc>) -> Outcome {
        let failed = |error| Outcome {
            status: None,
            error: Some(error),
        };
        // The address is checked again: the operator may have taken its origin off the list since it was saved.
        let origins = &state.config.webhook_private_origins;
        let Some(url) = Url::parse(&delivery.url)
            .ok()
            .filter(|url| address_allowed(origins, url))
        else {
            return failed(DeliveryError::AddressRefused);
        };
        let client = if is_private_origin(origins, &url) {
            &self.private
        } else {
            &self.public
        };
        let body = delivery.payload.to_string();
        let Some(signature) = delivery
            .secret(state.cipher.as_deref())
            .and_then(|secret| sign(secret.as_str(), delivery.id, now.timestamp(), &body))
        else {
            return failed(DeliveryError::SecretUnreadable);
        };
        let answer = client
            .post(url)
            .header(CONTENT_TYPE, "application/json")
            .header("webhook-id", delivery.id.to_string())
            .header("webhook-timestamp", now.timestamp())
            .header("webhook-signature", signature)
            .body(body)
            .send()
            .await;
        match answer {
            Ok(answer) => Outcome {
                status: Some(answer.status().as_u16()),
                error: (!answer.status().is_success()).then_some(DeliveryError::Status),
            },
            Err(err) if err.is_timeout() => failed(DeliveryError::Timeout),
            Err(_) => failed(DeliveryError::Unreachable),
        }
    }

    /// Sends every delivery that is due at `now`, at once, and answers how many there were. A test calls it directly.
    pub async fn send_due(&self, state: &AppState, now: DateTime<Utc>) -> Result<usize, AppError> {
        let due = webhooks::claim(&state.db, now).await?;
        let settled = join_all(due.iter().map(|delivery| async move {
            let outcome = self.attempt(state, delivery, now).await;
            webhooks::settle(&state.db, delivery, outcome, now).await
        }))
        .await;
        settled.into_iter().collect::<Result<Vec<()>, _>>()?;
        Ok(due.len())
    }
}

/// The `webhook-signature` of a body: `v1,` and the base64 of the HMAC-SHA256 of `id.timestamp.body`, as Standard Webhooks says.
/// `None` when the secret does not have the form of one.
pub fn sign(secret: &str, id: Uuid, timestamp: i64, body: &str) -> Option<String> {
    let key = Zeroizing::new(STANDARD.decode(secret.strip_prefix(SECRET_PREFIX)?).ok()?);
    let mut mac = Hmac::<Sha256>::new_from_slice(&key).ok()?;
    mac.update(format!("{id}.{timestamp}.{body}").as_bytes());
    Some(format!(
        "v1,{}",
        STANDARD.encode(mac.finalize().into_bytes())
    ))
}

/// Sends the deliveries until the task is dropped. An error is logged and the next look tries again.
pub async fn run(state: AppState, sender: Sender) {
    let mut pruned: Option<DateTime<Utc>> = None;
    loop {
        let now = Utc::now();
        if pruned.is_none_or(|last| now - last >= PRUNE_PAUSE) {
            if let Err(err) = webhooks::prune(&state.db, now).await {
                tracing::warn!(error = %err, "the old webhook deliveries could not be deleted");
            }
            pruned = Some(now);
        }
        match sender.send_due(&state, now).await {
            Ok(sent) if sent > 0 => continue,
            Ok(_) => {}
            Err(err) => tracing::warn!(error = %err, "the webhook deliveries could not be sent"),
        }
        tokio::time::sleep(IDLE_PAUSE).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The secret, the time and the body are the example of the Standard Webhooks libraries. The expected value was computed with
    /// another implementation of HMAC-SHA256 (Python's).
    #[test]
    fn a_signature_covers_the_id_the_time_and_the_body() {
        let secret = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";
        let id = Uuid::nil();
        let signed = sign(secret, id, 1_614_265_330, "{\"test\": 2432232314}").expect("signed");
        assert_eq!(signed, "v1,Y5/uRWupLQOPxe4D5mBYrd9dRGhY+xtWrnxDwy59WDE=");
        assert_ne!(
            Some(&signed),
            sign(secret, id, 1_614_265_331, "{\"test\": 2432232314}").as_ref()
        );
        assert_ne!(
            Some(&signed),
            sign(secret, id, 1_614_265_330, "{}").as_ref()
        );
        assert_eq!(sign("not a secret", id, 0, "{}"), None);
    }
}
