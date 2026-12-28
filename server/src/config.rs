//! Configuration read from the environment (SPEC section 2). Unset and empty variables take their default.

use std::{
    fmt,
    net::{IpAddr, SocketAddr},
    path::PathBuf,
};

use axum::http::HeaderValue;

use crate::secrets::SecretKey;

/// Development database of `compose.yaml`. Real deployments always set `DATABASE_URL`.
pub const DEFAULT_DATABASE_URL: &str = "postgres://qdesk:qdesk_dev@127.0.0.1:54329/taskel";

const DEFAULT_BIND: &str = "127.0.0.1:8787";
const DEFAULT_PUBLIC_URL: &str = "http://localhost:8787";
const DEFAULT_CORS_ORIGINS: &str =
    "http://localhost:3000,tauri://localhost,http://tauri.localhost,https://tauri.localhost";
const DEFAULT_DATA_DIR: &str = "./data";

/// `max_tokens` of one model turn, when `TASKEL_ASSISTANT_MAX_TOKENS` is unset (milestone M6-S, operator configuration).
pub const DEFAULT_ASSISTANT_MAX_TOKENS: u32 = 16_000;
/// Messages one user may send to the assistant in an hour.
pub const DEFAULT_ASSISTANT_MESSAGES_PER_HOUR: u32 = 40;
/// User messages in one assistant session.
pub const DEFAULT_ASSISTANT_MAX_TURNS: u32 = 30;
/// Model turns that call the tool, for one message.
pub const DEFAULT_ASSISTANT_MAX_TOOL_ITERATIONS: u32 = 4;
/// Tokens (input and output together) the whole server may spend on the assistant in one UTC day.
pub const DEFAULT_ASSISTANT_DAILY_TOKEN_BUDGET: u64 = 2_000_000;
/// Tokens one conversation may spend, when `TASKEL_ASSISTANT_SESSION_TOKENS` is unset (milestone M6 security review; a setting since
/// M5-0S, item 6).
pub const DEFAULT_ASSISTANT_SESSION_TOKENS: u64 = 400_000;
/// Tokens one user may spend in a UTC day, when `TASKEL_ASSISTANT_USER_DAILY_TOKENS` is unset (the same origin).
pub const DEFAULT_ASSISTANT_USER_DAILY_TOKENS: u64 = 400_000;

/// Server configuration (SPEC section 2). `Debug` redacts the database password and the master key.
#[derive(Clone)]
pub struct Config {
    /// PostgreSQL connection string, password included.
    pub database_url: String,
    /// Listen address of the server.
    pub bind: SocketAddr,
    /// External base URL used in OAuth metadata and links.
    pub public_url: String,
    /// Base URL of the web app, without a trailing slash. Invitation links are built from it.
    pub web_url: String,
    /// Browser origins allowed by CORS.
    pub cors_origins: Vec<HeaderValue>,
    /// Data folder: the attachments live below it, and so does the key file of the provider keys (`secret.key`).
    pub data_dir: PathBuf,
    /// Exported web app served at `/`, when set.
    pub static_dir: Option<PathBuf>,
    /// The commit this build was made from (`TASKEL_COMMIT`), which `/healthz` shows. The image on GitHub sets it.
    pub commit: Option<String>,
    /// The operator's file of pinned OAuth clients (`TASKEL_OAUTH_CLIENTS_FILE`), read at start (milestone M5-A). Unset: every client
    /// is fetched, and none is pinned.
    pub oauth_clients_file: Option<PathBuf>,
    /// The master key of the sealed provider keys (`TASKEL_SECRET_KEY`). Unset, `serve` loads or creates the key file in
    /// `data_dir` before it starts (see `crate::secrets`).
    pub secret_key: Option<SecretKey>,
    /// The operator's limits of the ticket assistant (milestone M6-S, operator configuration).
    pub assistant: AssistantLimits,
    /// The origins inside a private network, or without TLS, that a webhook may call (`TASKEL_WEBHOOK_PRIVATE_ORIGINS`, a
    /// comma-separated list). Empty by default: a webhook calls only public `https` addresses.
    pub webhook_private_origins: Vec<String>,
    /// Password of the development accounts that `seed` creates (`TASKEL_SEED_PASSWORD`). Unset, `seed` refuses to run.
    pub seed_password: Option<String>,
    /// Password of the administrator that `create-admin` creates (`TASKEL_ADMIN_PASSWORD`). Unset, the command reads the
    /// password from standard input.
    pub admin_password: Option<String>,
    /// Password of the demo accounts that `seed --demo` creates (`TASKEL_DEMO_PASSWORD`, milestone M7-A). Unset, `seed --demo`
    /// generates one and prints it once.
    pub demo_password: Option<String>,
}

/// The limits of the ticket assistant that the operator sets (milestone M6-S, "Operator configuration"). The model, the
/// effort and the provider are not here: they live in the administration panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssistantLimits {
    /// The origins that a connection's own address may be (`TASKEL_ASSISTANT_CUSTOM_ORIGINS`, a comma-separated list, each read by
    /// [`allowed_origin`]). The only switch of custom addresses (milestone M6, security review): empty by default, so no connection
    /// carries an address of its own, and the gates list the stand-in's origin.
    pub custom_origins: Vec<String>,
    /// `max_tokens` of one model turn (`TASKEL_ASSISTANT_MAX_TOKENS`, 1 to 128 000).
    pub max_tokens: u32,
    /// Messages per user per hour (`TASKEL_ASSISTANT_MESSAGES_PER_HOUR`, 1 to 10 000).
    pub messages_per_hour: u32,
    /// User messages per session (`TASKEL_ASSISTANT_MAX_TURNS`, 1 to 1 000).
    pub max_turns: u32,
    /// Model turns that call the tool, per message (`TASKEL_ASSISTANT_MAX_TOOL_ITERATIONS`, 1 to 20).
    pub max_tool_iterations: u32,
    /// Tokens of the whole server per UTC day (`TASKEL_ASSISTANT_DAILY_TOKEN_BUDGET`). `0` turns the assistant off.
    pub daily_token_budget: u64,
    /// Tokens one conversation may spend (`TASKEL_ASSISTANT_SESSION_TOKENS`, 1 to 1 000 000 000). Past it the conversation takes no more
    /// messages.
    pub session_tokens: u64,
    /// Tokens one user may spend in a UTC day, the reservations of the running calls included (`TASKEL_ASSISTANT_USER_DAILY_TOKENS`, 1 to
    /// 1 000 000 000). The day's budget still bounds the whole server.
    pub user_daily_tokens: u64,
}

impl Default for AssistantLimits {
    /// The defaults of the milestone, without a custom address.
    fn default() -> Self {
        Self {
            custom_origins: Vec::new(),
            max_tokens: DEFAULT_ASSISTANT_MAX_TOKENS,
            messages_per_hour: DEFAULT_ASSISTANT_MESSAGES_PER_HOUR,
            max_turns: DEFAULT_ASSISTANT_MAX_TURNS,
            max_tool_iterations: DEFAULT_ASSISTANT_MAX_TOOL_ITERATIONS,
            daily_token_budget: DEFAULT_ASSISTANT_DAILY_TOKEN_BUDGET,
            session_tokens: DEFAULT_ASSISTANT_SESSION_TOKENS,
            user_daily_tokens: DEFAULT_ASSISTANT_USER_DAILY_TOKENS,
        }
    }
}

/// A configuration variable holds a value the server cannot use.
#[derive(Debug, thiserror::Error)]
#[error("{name} is not valid: {reason}")]
pub struct ConfigError {
    name: &'static str,
    reason: String,
}

impl Config {
    /// Reads the configuration from the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Builds the configuration from any variable lookup. Tests use it to avoid touching the process environment.
    pub fn from_lookup<F>(lookup: F) -> Result<Self, ConfigError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let get = |name: &str| {
            lookup(name)
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        let or_default =
            |name: &str, default: &str| get(name).unwrap_or_else(|| default.to_owned());
        // Passwords are used exactly as they are set: no trimming. An empty value still counts as unset.
        let secret = |name: &str| lookup(name).filter(|value| !value.is_empty());

        let bind_text = or_default("TASKEL_BIND", DEFAULT_BIND);
        let bind = bind_text.parse::<SocketAddr>().map_err(|err| ConfigError {
            name: "TASKEL_BIND",
            reason: err.to_string(),
        })?;

        let cors_origins = or_default("TASKEL_CORS_ORIGINS", DEFAULT_CORS_ORIGINS)
            .split(',')
            .map(str::trim)
            .filter(|origin| !origin.is_empty())
            .map(|origin| {
                HeaderValue::from_str(origin).map_err(|_| ConfigError {
                    name: "TASKEL_CORS_ORIGINS",
                    reason: format!("{origin:?} is not a valid origin"),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;

        // The OAuth issuer and resource are built from this value, so it is an origin and nothing else (milestone M5-A).
        let public_is_set = get("TASKEL_PUBLIC_URL").is_some();
        let public_url = public_origin(&or_default("TASKEL_PUBLIC_URL", DEFAULT_PUBLIC_URL))?;
        // A listen address beyond loopback serves the team through a proxy that ends TLS, so the origin the team opens must be named
        // and be https. The default http origin of development is refused there (milestone M7 review).
        let beyond_loopback = !bind.ip().is_loopback();
        if beyond_loopback && !(public_is_set && public_url.starts_with("https://")) {
            return Err(ConfigError {
                name: "TASKEL_PUBLIC_URL",
                reason: format!(
                    "TASKEL_BIND is {bind}, beyond loopback, so TASKEL_PUBLIC_URL must name the https origin the team opens, such as https://desk.example.com"
                ),
            });
        }
        // The https origin above names the proxy's address, not the listener: the server itself speaks plain HTTP. So a listener beyond
        // loopback also needs the operator's confirmation that a TLS proxy stands in front of it (milestone M7 review, second read).
        let tls_proxy = match get("TASKEL_TLS_PROXY").as_deref() {
            None => false,
            Some("1") => true,
            Some(other) => {
                return Err(ConfigError {
                    name: "TASKEL_TLS_PROXY",
                    reason: format!("{other:?} is not a value: use 1, or leave the variable unset"),
                });
            }
        };
        if beyond_loopback && !tls_proxy {
            return Err(ConfigError {
                name: "TASKEL_TLS_PROXY",
                reason: format!(
                    "TASKEL_BIND is {bind}, beyond loopback: set TASKEL_TLS_PROXY=1 only when a TLS proxy ends https in front of it (docs/deploy.md)"
                ),
            });
        }
        // TASKEL_WEB_URL falls back to TASKEL_PUBLIC_URL (milestone M1: invitation links). Its links carry a token that sets a password, so it is
        // an origin under the same rule, and https as well when the listener is beyond loopback (milestone M7 review, second read).
        let web_url = web_origin(
            &or_default("TASKEL_WEB_URL", &public_url),
            beyond_loopback,
            bind,
        )?;

        let secret_key = match get("TASKEL_SECRET_KEY") {
            None => None,
            Some(text) => Some(SecretKey::from_base64(&text).map_err(|reason| ConfigError {
                name: "TASKEL_SECRET_KEY",
                reason,
            })?),
        };

        let assistant = assistant_limits(&get)?;

        Ok(Self {
            database_url: database_address(&or_default("DATABASE_URL", DEFAULT_DATABASE_URL))?,
            bind,
            public_url,
            web_url,
            cors_origins,
            data_dir: PathBuf::from(or_default("TASKEL_DATA_DIR", DEFAULT_DATA_DIR)),
            static_dir: get("TASKEL_STATIC_DIR").map(PathBuf::from),
            commit: get("TASKEL_COMMIT"),
            oauth_clients_file: get("TASKEL_OAUTH_CLIENTS_FILE").map(PathBuf::from),
            secret_key,
            assistant,
            webhook_private_origins: webhook_private_origins(&get)?,
            seed_password: secret("TASKEL_SEED_PASSWORD"),
            admin_password: secret("TASKEL_ADMIN_PASSWORD"),
            demo_password: secret("TASKEL_DEMO_PASSWORD"),
        })
    }
}

/// Reads `TASKEL_WEBHOOK_PRIVATE_ORIGINS`: `http` or `https` origins, with no path, query, fragment or credentials.
fn webhook_private_origins<G>(get: &G) -> Result<Vec<String>, ConfigError>
where
    G: Fn(&str) -> Option<String>,
{
    get("TASKEL_WEBHOOK_PRIVATE_ORIGINS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|origin| !origin.is_empty())
        .map(|raw| {
            reqwest::Url::parse(raw)
                .ok()
                .filter(|url| matches!(url.scheme(), "http" | "https"))
                .filter(|url| url.username().is_empty() && url.password().is_none())
                .filter(|url| {
                    url.path() == "/" && url.query().is_none() && url.fragment().is_none()
                })
                .map(|url| url.origin().ascii_serialization())
                .ok_or_else(|| ConfigError {
                    name: "TASKEL_WEBHOOK_PRIVATE_ORIGINS",
                    reason: format!("use origins such as http://10.0.0.5:8080, not {raw:?}"),
                })
        })
        .collect()
}

/// Reads the assistant's operator limits. Each one has a range; a value outside it, or one that is not a whole number, is an
/// error that names the variable.
fn assistant_limits<G>(get: &G) -> Result<AssistantLimits, ConfigError>
where
    G: Fn(&str) -> Option<String>,
{
    let whole =
        |name: &'static str, default: u64, min: u64, max: u64| -> Result<u64, ConfigError> {
            match get(name) {
                None => Ok(default),
                Some(text) => text
                    .parse::<u64>()
                    .ok()
                    .filter(|value| (min..=max).contains(value))
                    .ok_or_else(|| ConfigError {
                        name,
                        reason: format!("use a whole number from {min} to {max}, not {text:?}"),
                    }),
            }
        };
    let custom_origins = match get("TASKEL_ASSISTANT_CUSTOM_ORIGINS") {
        None => Vec::new(),
        Some(text) => text
            .split(',')
            .map(str::trim)
            .filter(|origin| !origin.is_empty())
            .map(|origin| {
                allowed_origin(origin).ok_or_else(|| ConfigError {
                    name: "TASKEL_ASSISTANT_CUSTOM_ORIGINS",
                    reason: format!(
                        "use origins such as https://models.example.com or http://127.0.0.1:8799, not {origin:?}"
                    ),
                })
            })
            .collect::<Result<Vec<_>, _>>()?,
    };
    let defaults = AssistantLimits::default();
    Ok(AssistantLimits {
        custom_origins,
        max_tokens: whole(
            "TASKEL_ASSISTANT_MAX_TOKENS",
            u64::from(defaults.max_tokens),
            1,
            128_000,
        )? as u32,
        messages_per_hour: whole(
            "TASKEL_ASSISTANT_MESSAGES_PER_HOUR",
            u64::from(defaults.messages_per_hour),
            1,
            10_000,
        )? as u32,
        max_turns: whole(
            "TASKEL_ASSISTANT_MAX_TURNS",
            u64::from(defaults.max_turns),
            1,
            1_000,
        )? as u32,
        max_tool_iterations: whole(
            "TASKEL_ASSISTANT_MAX_TOOL_ITERATIONS",
            u64::from(defaults.max_tool_iterations),
            1,
            20,
        )? as u32,
        daily_token_budget: whole(
            "TASKEL_ASSISTANT_DAILY_TOKEN_BUDGET",
            defaults.daily_token_budget,
            0,
            u64::MAX / 2,
        )?,
        session_tokens: whole(
            "TASKEL_ASSISTANT_SESSION_TOKENS",
            defaults.session_tokens,
            1,
            1_000_000_000,
        )?,
        user_daily_tokens: whole(
            "TASKEL_ASSISTANT_USER_DAILY_TOKENS",
            defaults.user_daily_tokens,
            1,
            1_000_000_000,
        )?,
    })
}

/// The origin of an address that a connection may carry (milestone M6-S, "Custom addresses"): `https` on any host, or `http` on an
/// address of the loopback range written as an IP (`127.0.0.1`, `[::1]`), with no path, query, fragment or credentials. A name such
/// as `localhost` is not one: a name is resolved when a call goes out, and a name that resolves inside the machine or its private
/// networks is refused then (`assistant::providers`). Returns the origin as it is stored, or `None` for any other address.
pub fn allowed_origin(raw: &str) -> Option<String> {
    let url = reqwest::Url::parse(raw.trim()).ok()?;
    let host = url.host_str()?;
    let literal = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
        .ok();
    let scheme_allowed = match url.scheme() {
        "https" => !host.eq_ignore_ascii_case("localhost"),
        "http" => literal.is_some_and(|ip| ip.is_loopback()),
        _ => false,
    };
    let bare = url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && matches!(url.path(), "" | "/");
    (scheme_allowed && bare).then(|| url.origin().ascii_serialization())
}

/// What a refused `DATABASE_URL` is told to do instead (milestone M7 review).
const PASSWORD_HINT: &str = "its password holds a '/', '?' or '#' that ends the address before the host: use a password of hexadecimal \
     characters (openssl rand -hex 32), or write the password percent-encoded";

/// The PostgreSQL address (`DATABASE_URL`) as it is set (milestone M7 review). The password goes into the address unchanged, so a `/`,
/// `?` or `#` in it ends the address where the password ends, and the server would reach another host, or none. Such an address is
/// refused by name, with the fix. A password with `@` is fine: the address ends at its last `@`.
fn database_address(raw: &str) -> Result<String, ConfigError> {
    let refuse = |reason: &str| ConfigError {
        name: "DATABASE_URL",
        reason: reason.to_owned(),
    };
    let url = reqwest::Url::parse(raw).map_err(|_| refuse(PASSWORD_HINT))?;
    if !matches!(url.scheme(), "postgres" | "postgresql") || url.host_str().is_none() {
        return Err(refuse("use a postgres:// address with a host name"));
    }
    // A password that ended the address leaves its rest in the path, the query or the fragment, where an `@` shows it.
    let rest = [
        url.path(),
        url.query().unwrap_or(""),
        url.fragment().unwrap_or(""),
    ];
    if rest.iter().any(|part| part.contains('@')) {
        return Err(refuse(PASSWORD_HINT));
    }
    Ok(raw.to_owned())
}

/// The origin of `TASKEL_PUBLIC_URL` (milestone M5-A): `http` or `https` with a host, and nothing else. The OAuth issuer is this origin, so
/// a value with a path, a query, a fragment or credentials is refused. A trailing slash is dropped.
fn public_origin(raw: &str) -> Result<String, ConfigError> {
    origin_of("TASKEL_PUBLIC_URL", raw)
}

/// The origin of `TASKEL_WEB_URL` (milestone M7 review, second read): the origin rule of `TASKEL_PUBLIC_URL`, and `https` when the listener is
/// beyond loopback. The web app is served from one origin with the API (SPEC section 1), so its base is an origin too.
fn web_origin(raw: &str, beyond_loopback: bool, bind: SocketAddr) -> Result<String, ConfigError> {
    let origin = origin_of("TASKEL_WEB_URL", raw)?;
    if beyond_loopback && !origin.starts_with("https://") {
        return Err(ConfigError {
            name: "TASKEL_WEB_URL",
            reason: format!(
                "TASKEL_BIND is {bind}, beyond loopback, so TASKEL_WEB_URL must name the https origin of the web app, such as https://desk.example.com"
            ),
        });
    }
    Ok(origin)
}

/// The origin that a variable names: `http` or `https` with a host, and nothing else, with a trailing slash dropped. A refused value
/// is named by `name`.
fn origin_of(name: &'static str, raw: &str) -> Result<String, ConfigError> {
    let refuse = |reason: &str| ConfigError {
        name,
        reason: reason.to_owned(),
    };
    let url = reqwest::Url::parse(raw)
        .map_err(|_| refuse("use an address such as https://desk.example"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(refuse("use an http or https address with a host name"));
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(refuse("the address has no user, query or fragment"));
    }
    if url.path() != "/" {
        return Err(refuse(
            "the address is an origin: it has no path, such as /taskel",
        ));
    }
    Ok(url.origin().ascii_serialization())
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("database_url", &"<redacted>")
            .field("bind", &self.bind)
            .field("public_url", &self.public_url)
            .field("web_url", &self.web_url)
            .field("cors_origins", &self.cors_origins)
            .field("data_dir", &self.data_dir)
            .field("static_dir", &self.static_dir)
            .field("commit", &self.commit)
            .field("oauth_clients_file", &self.oauth_clients_file)
            .field(
                "secret_key",
                &self.secret_key.as_ref().map(|_| "<redacted>"),
            )
            .field("assistant", &self.assistant)
            .field(
                "seed_password",
                &self.seed_password.as_ref().map(|_| "<redacted>"),
            )
            .field(
                "admin_password",
                &self.admin_password.as_ref().map(|_| "<redacted>"),
            )
            .field(
                "demo_password",
                &self.demo_password.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A valid master key of 32 bytes in base64 (the value is a test value, not a secret).
    const TEST_KEY: &str = "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=";

    fn from_vars(vars: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let vars: Vec<(String, String)> = vars
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        Config::from_lookup(|name| {
            vars.iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        })
    }

    #[test]
    fn defaults_match_the_spec() {
        let config = from_vars(&[]).expect("the defaults are valid");

        assert_eq!(config.database_url, DEFAULT_DATABASE_URL);
        assert_eq!(
            config.bind,
            "127.0.0.1:8787".parse::<SocketAddr>().expect("address")
        );
        assert_eq!(config.cors_origins.len(), 4);
        assert!(config.static_dir.is_none());
        assert!(config.secret_key.is_none(), "unset: the key file is used");
        assert_eq!(config.assistant, AssistantLimits::default());
        assert!(config.assistant.custom_origins.is_empty());
        assert_eq!(config.assistant.max_tokens, 16_000);
        assert_eq!(config.assistant.messages_per_hour, 40);
        assert_eq!(config.assistant.max_turns, 30);
        assert_eq!(config.assistant.max_tool_iterations, 4);
        assert_eq!(config.assistant.daily_token_budget, 2_000_000);
    }

    #[test]
    fn empty_values_count_as_unset() {
        let config =
            from_vars(&[("TASKEL_SECRET_KEY", "  "), ("TASKEL_STATIC_DIR", "")]).expect("valid");

        assert!(config.secret_key.is_none());
        assert!(config.static_dir.is_none());
    }

    #[test]
    fn a_master_key_in_base64_is_read_and_a_malformed_one_stops_the_start() {
        let config = from_vars(&[("TASKEL_SECRET_KEY", TEST_KEY)]).expect("valid");
        assert!(config.secret_key.is_some());

        let err =
            from_vars(&[("TASKEL_SECRET_KEY", "c2hvcnQ=")]).expect_err("a short key is refused");
        assert!(
            err.to_string()
                .starts_with("TASKEL_SECRET_KEY is not valid"),
            "{err}"
        );
        assert!(
            !err.to_string().contains("c2hvcnQ="),
            "the value is not shown: {err}"
        );
        let err = from_vars(&[("TASKEL_SECRET_KEY", "***")]).expect_err("not base64");
        assert!(
            err.to_string()
                .starts_with("TASKEL_SECRET_KEY is not valid"),
            "{err}"
        );
    }

    #[test]
    fn invalid_bind_is_reported_by_name() {
        let err =
            from_vars(&[("TASKEL_BIND", "not-an-address")]).expect_err("the address is invalid");

        assert!(
            err.to_string().starts_with("TASKEL_BIND is not valid"),
            "{err}"
        );
    }

    #[test]
    fn web_url_defaults_to_the_public_url() {
        let config = from_vars(&[("TASKEL_PUBLIC_URL", "https://desk.example")]).expect("valid");

        assert_eq!(config.web_url, "https://desk.example");
    }

    #[test]
    fn web_url_is_its_own_setting_without_a_trailing_slash() {
        let config = from_vars(&[
            ("TASKEL_PUBLIC_URL", "http://localhost:8787"),
            ("TASKEL_WEB_URL", "http://localhost:3000/"),
        ])
        .expect("valid");

        assert_eq!(config.web_url, "http://localhost:3000");
        assert_eq!(config.public_url, "http://localhost:8787");
    }

    #[test]
    fn operator_passwords_are_optional_and_never_shown() {
        let unset = from_vars(&[("TASKEL_SEED_PASSWORD", ""), ("TASKEL_ADMIN_PASSWORD", " ")])
            .expect("valid");
        assert!(unset.seed_password.is_none());
        assert_eq!(unset.admin_password.as_deref(), Some(" "), "kept as typed");

        let set = from_vars(&[
            ("TASKEL_SEED_PASSWORD", "seed-secret-value"),
            ("TASKEL_ADMIN_PASSWORD", "admin-secret-value"),
        ])
        .expect("valid");
        assert_eq!(set.seed_password.as_deref(), Some("seed-secret-value"));
        let shown = format!("{set:?}");

        assert!(!shown.contains("seed-secret-value"), "{shown}");
        assert!(!shown.contains("admin-secret-value"), "{shown}");
    }

    #[test]
    fn the_demo_password_is_read_as_set_and_never_shown() {
        let unset = from_vars(&[("TASKEL_DEMO_PASSWORD", "")]).expect("valid");
        assert!(unset.demo_password.is_none(), "an empty value is unset");

        let set = from_vars(&[("TASKEL_DEMO_PASSWORD", " demo-secret-value ")]).expect("valid");
        assert_eq!(
            set.demo_password.as_deref(),
            Some(" demo-secret-value "),
            "kept as set, never trimmed"
        );
        let shown = format!("{set:?}");
        assert!(!shown.contains("demo-secret-value"), "{shown}");
        assert!(shown.contains("demo_password"), "{shown}");
    }

    #[test]
    fn debug_output_hides_secrets() {
        let config = from_vars(&[("TASKEL_SECRET_KEY", TEST_KEY)]).expect("valid");
        let shown = format!("{config:?}");

        assert!(!shown.contains("qdesk_dev"), "{shown}");
        assert!(!shown.contains(TEST_KEY), "{shown}");
        assert!(
            shown.contains("secret_key: Some(\"<redacted>\")"),
            "{shown}"
        );
    }

    #[test]
    fn the_session_and_user_token_shares_are_settings_with_the_same_defaults() {
        let config = from_vars(&[]).expect("valid");
        assert_eq!(config.assistant.session_tokens, 400_000);
        assert_eq!(config.assistant.user_daily_tokens, 400_000);

        let config = from_vars(&[
            ("TASKEL_ASSISTANT_SESSION_TOKENS", "120000"),
            ("TASKEL_ASSISTANT_USER_DAILY_TOKENS", "50000"),
        ])
        .expect("valid");
        assert_eq!(config.assistant.session_tokens, 120_000);
        assert_eq!(config.assistant.user_daily_tokens, 50_000);

        let err =
            from_vars(&[("TASKEL_ASSISTANT_USER_DAILY_TOKENS", "0")]).expect_err("below the range");
        assert!(
            err.to_string()
                .starts_with("TASKEL_ASSISTANT_USER_DAILY_TOKENS"),
            "{err}"
        );
    }

    #[test]
    fn the_custom_origins_are_listed_as_origins_and_refused_by_name_otherwise() {
        let config = from_vars(&[(
            "TASKEL_ASSISTANT_CUSTOM_ORIGINS",
            " http://127.0.0.1:8799 , https://models.example.com/ ",
        )])
        .expect("two origins are listed");
        assert_eq!(
            config.assistant.custom_origins,
            ["http://127.0.0.1:8799", "https://models.example.com"],
            "each one is stored as its origin"
        );
        assert!(
            from_vars(&[])
                .expect("the defaults")
                .assistant
                .custom_origins
                .is_empty(),
            "no origin is listed by default"
        );
        for bad in [
            "http://localhost:8799",
            "https://localhost:8799",
            "http://models.example.com",
            "http://192.168.10.5:8799",
            "https://models.example.com/v1",
            "https://user:pass@models.example.com",
            "ftp://127.0.0.1:8799",
        ] {
            let err = from_vars(&[("TASKEL_ASSISTANT_CUSTOM_ORIGINS", bad)]).expect_err(bad);
            assert!(
                err.to_string()
                    .starts_with("TASKEL_ASSISTANT_CUSTOM_ORIGINS"),
                "{bad}: {err}"
            );
        }
    }

    #[test]
    fn the_assistant_limits_are_read_and_checked_by_name() {
        let config = from_vars(&[
            ("TASKEL_ASSISTANT_MAX_TOKENS", "8000"),
            ("TASKEL_ASSISTANT_DAILY_TOKEN_BUDGET", "0"),
        ])
        .expect("valid");
        assert_eq!(config.assistant.max_tokens, 8000);
        assert_eq!(config.assistant.daily_token_budget, 0, "0 turns it off");

        let err = from_vars(&[("TASKEL_ASSISTANT_MAX_TURNS", "0")]).expect_err("below the range");
        assert!(
            err.to_string().starts_with("TASKEL_ASSISTANT_MAX_TURNS"),
            "{err}"
        );
        let err = from_vars(&[("TASKEL_ASSISTANT_MAX_TOOL_ITERATIONS", "many")])
            .expect_err("not a number");
        assert!(
            err.to_string()
                .starts_with("TASKEL_ASSISTANT_MAX_TOOL_ITERATIONS"),
            "{err}"
        );
    }

    #[test]
    fn the_public_address_is_an_origin_and_anything_more_is_refused_by_name() {
        // The OAuth issuer is this origin (milestone M5-A): a trailing slash is dropped, a path, query, fragment or credentials are not.
        let config = from_vars(&[("TASKEL_PUBLIC_URL", "https://desk.example/")]).expect("valid");
        assert_eq!(config.public_url, "https://desk.example");
        for bad in [
            "https://desk.example/taskel",
            "https://desk.example?next=1",
            "https://desk.example#top",
            "https://user@desk.example",
            "ftp://desk.example",
            "not an address",
        ] {
            let err = from_vars(&[("TASKEL_PUBLIC_URL", bad)]).expect_err(bad);
            assert!(
                err.to_string().starts_with("TASKEL_PUBLIC_URL"),
                "{bad}: {err}"
            );
        }
    }

    #[test]
    fn a_listen_address_beyond_loopback_needs_a_named_https_public_url() {
        // M7 review: a bind beyond loopback serves logins over the origin the team opens, so that origin must be given and be https.
        for (bind, public) in [
            ("0.0.0.0:8787", None),
            ("0.0.0.0:8787", Some("http://desk.example.test")),
            ("[::]:8787", Some("http://desk.example.test")),
            ("0.0.0.0:8787", Some("http://localhost:8787")),
        ] {
            let mut vars = vec![("TASKEL_BIND", bind)];
            vars.extend(public.map(|value| ("TASKEL_PUBLIC_URL", value)));
            let err = from_vars(&vars).expect_err(bind);
            assert!(
                err.to_string()
                    .starts_with("TASKEL_PUBLIC_URL is not valid"),
                "{bind} {public:?}: {err}"
            );
        }
        let config = from_vars(&[
            ("TASKEL_BIND", "0.0.0.0:8787"),
            ("TASKEL_PUBLIC_URL", "https://desk.example.test"),
            ("TASKEL_TLS_PROXY", "1"),
        ])
        .expect(
            "an https origin named for a bind beyond loopback, with the proxy confirmed, is valid",
        );
        assert_eq!(config.public_url, "https://desk.example.test");
        // Loopback keeps the development default, and the loopback names need no origin.
        assert!(from_vars(&[("TASKEL_BIND", "127.0.0.1:8787")]).is_ok());
        assert!(from_vars(&[("TASKEL_BIND", "[::1]:8787")]).is_ok());
    }

    #[test]
    fn a_listen_address_beyond_loopback_needs_the_tls_proxy_confirmation() {
        // M7 review, second read: the https origin names the proxy's address, not the listener, which speaks plain HTTP. Without the
        // operator's TASKEL_TLS_PROXY=1 the start stops, and names the variable; so does any other value.
        let https = ("TASKEL_PUBLIC_URL", "https://desk.example.test");
        for bind in ["0.0.0.0:8787", "[::]:8787", "192.168.10.5:8787"] {
            let err = from_vars(&[("TASKEL_BIND", bind), https]).expect_err(bind);
            assert!(
                err.to_string().starts_with("TASKEL_TLS_PROXY is not valid"),
                "{bind}: {err}"
            );
        }
        for value in ["0", "yes", "true"] {
            let err = from_vars(&[
                ("TASKEL_BIND", "0.0.0.0:8787"),
                https,
                ("TASKEL_TLS_PROXY", value),
            ])
            .expect_err(value);
            assert!(
                err.to_string().starts_with("TASKEL_TLS_PROXY is not valid"),
                "{value}: {err}"
            );
        }
        // The confirmation is needed only beyond loopback: a loopback listener takes it harmlessly, and without it is fine.
        assert!(from_vars(&[("TASKEL_BIND", "127.0.0.1:8787"), ("TASKEL_TLS_PROXY", "1")]).is_ok());
        assert!(from_vars(&[("TASKEL_BIND", "127.0.0.1:8787")]).is_ok());
    }

    #[test]
    fn the_web_url_is_an_origin_and_https_beyond_loopback() {
        // M7 review, second read: the invitation links carry a token that sets a password, so beyond loopback the web app is https too.
        let config = from_vars(&[
            ("TASKEL_PUBLIC_URL", "https://desk.example"),
            ("TASKEL_WEB_URL", "https://desk.example/"),
        ])
        .expect("valid");
        assert_eq!(config.web_url, "https://desk.example");
        for bad in [
            "https://desk.example/app",
            "https://desk.example?next=1",
            "https://user@desk.example",
            "ftp://desk.example",
            "not an address",
        ] {
            let err = from_vars(&[("TASKEL_WEB_URL", bad)]).expect_err(bad);
            assert!(
                err.to_string().starts_with("TASKEL_WEB_URL is not valid"),
                "{bad}: {err}"
            );
        }
        // An http web app beyond loopback is refused by name, whatever the public origin is.
        let err = from_vars(&[
            ("TASKEL_BIND", "0.0.0.0:8787"),
            ("TASKEL_PUBLIC_URL", "https://desk.example"),
            ("TASKEL_TLS_PROXY", "1"),
            ("TASKEL_WEB_URL", "http://desk.example"),
        ])
        .expect_err("http beyond loopback");
        assert!(
            err.to_string().starts_with("TASKEL_WEB_URL is not valid"),
            "{err}"
        );
        let config = from_vars(&[
            ("TASKEL_BIND", "0.0.0.0:8787"),
            ("TASKEL_PUBLIC_URL", "https://desk.example"),
            ("TASKEL_TLS_PROXY", "1"),
            ("TASKEL_WEB_URL", "https://app.desk.example"),
        ])
        .expect("an https web app beyond loopback is valid");
        assert_eq!(config.web_url, "https://app.desk.example");
        // The development web app on loopback stays http.
        assert!(from_vars(&[("TASKEL_WEB_URL", "http://localhost:3000")]).is_ok());
    }

    #[test]
    fn a_database_address_whose_password_ends_it_early_is_refused_by_name() {
        // M7 review: a password with `/`, `?` or `#` in it ends the address before the host, so the server would never reach the database.
        for good in [
            "postgres://qdesk:0a1b2c3d@db:5432/taskel",
            "postgres://qdesk:abc%2Fdef@db:5432/taskel",
            "postgres://qdesk:pass@word@db:5432/taskel",
            "postgresql://qdesk:qdesk_dev@127.0.0.1:54329/taskel",
        ] {
            let config = from_vars(&[("DATABASE_URL", good)]).expect(good);
            assert_eq!(config.database_url, good);
        }
        for bad in [
            "postgres://qdesk:abc/def@db:5432/taskel",
            "postgres://qdesk:12/34@db:5432/taskel",
            "postgres://qdesk:12?34@db:5432/taskel",
            "postgres://qdesk:12#34@db:5432/taskel",
            "mysql://qdesk:qdesk_dev@db:3306/taskel",
            "not an address",
        ] {
            let err = from_vars(&[("DATABASE_URL", bad)]).expect_err(bad);
            assert!(
                err.to_string().starts_with("DATABASE_URL is not valid"),
                "{bad}: {err}"
            );
            assert!(
                !err.to_string().contains("qdesk:"),
                "the address is not shown: {err}"
            );
        }
    }

    #[test]
    fn the_known_clients_file_is_read_from_its_variable() {
        assert!(
            from_vars(&[]).expect("valid").oauth_clients_file.is_none(),
            "unset: no client is pinned"
        );
        let config =
            from_vars(&[("TASKEL_OAUTH_CLIENTS_FILE", "config/clients.json")]).expect("valid");
        assert_eq!(
            config.oauth_clients_file.as_deref(),
            Some(std::path::Path::new("config/clients.json"))
        );
    }
}
