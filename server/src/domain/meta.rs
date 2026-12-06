//! Server metadata (`GET /api/v1/meta`).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Product name shown by the server and the apps.
pub const PRODUCT_NAME: &str = "Taskel";

/// Response of `GET /api/v1/meta`. Exported to `app/src/types/api` by `scripts/gen-types.sh`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MetaDto {
    pub name: String,
    pub version: String,
    /// True when the ticket assistant is configured: a model is chosen and its connection's key can be read (milestone M6-S).
    pub assistant_enabled: bool,
}

/// Describes the running server. `assistant_enabled` is read from the settings by the handler (`domain::assistant::configured`).
pub fn describe(assistant_enabled: bool) -> MetaDto {
    MetaDto {
        name: PRODUCT_NAME.to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        assistant_enabled,
    }
}
