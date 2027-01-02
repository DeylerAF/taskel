//! Integration tests of the HTTP surface, driven through `build_app` (SPEC section 3, M0-A item 6, and milestone M1-A).
//! One test target keeps the shared helpers in `tests/common/mod.rs` used by every module.

#[path = "../common/mod.rs"]
mod common;

mod access;
mod activity;
mod agents;
mod assistant_chat;
mod assistant_messages;
mod assistant_settings;
mod attachment_sweep;
mod attachments;
mod clients;
mod concurrency;
mod control_chars;
mod cors;
mod errors;
mod headers;
mod health;
mod identity;
mod invites;
mod login;
mod mcp;
mod mcp_prompts;
mod mcp_reports;
mod mcp_tickets;
mod mcp_tools;
mod meta;
mod model_connections;
mod oauth;
mod oauth_flow;
mod operator;
#[cfg(unix)]
mod operator_tty;
mod permissions;
mod projects;
mod report_figures;
mod reports;
mod seed_demo;
mod sessions;
mod similar_and_portal;
mod solutions;
mod static_files;
mod task_list;
mod tasks;
mod thread_pages;
mod ticket_tasks;
mod tickets;
mod time;
mod tokens;
mod users;
mod web_csp;
mod webhooks;
mod work_permissions;
