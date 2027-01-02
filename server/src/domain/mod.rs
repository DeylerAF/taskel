//! Business rules and SQL (SPEC section 1). Nothing outside this module writes SQL or decides what a user may do.
//! DTOs that the frontend needs live next to the code that produces them and derive `ts_rs::TS`.

pub mod access;
pub mod activity;
pub mod agents;
pub mod api_tokens;
pub mod assistant;
pub mod assistant_draft;
pub mod assistant_exchange;
pub mod assistant_session;
pub mod attachments;
pub mod auth;
pub mod clients;
pub mod common;
pub mod file_check;
pub mod health;
pub mod installation;
pub mod invites;
pub mod mcp_calls;
pub mod meta;
pub mod model_connections;
pub mod oauth_clients;
pub mod oauth_grants;
pub mod oauth_requests;
pub mod oauth_tokens;
pub mod profiles;
pub mod projects;
pub mod reports;
pub mod sessions;
pub mod tasks;
pub mod ticket_messages;
pub mod ticket_solutions;
pub mod tickets;
pub mod time;
pub mod users;
pub mod validation;
pub mod webhooks;
