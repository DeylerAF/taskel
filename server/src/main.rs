//! Command line of the Taskel server (SPEC section 3): `serve` (the default), `migrate`, `create-admin` and `seed`.

use std::{
    io::{self, BufRead, IsTerminal},
    process::ExitCode,
};

use chrono::Utc;
use clap::{Parser, Subcommand};
use taskel_server::{
    AppError, Config, StartupError, connect_and_migrate,
    domain::{
        api_tokens::{self, CreateToken},
        common::{Locale, UserKind, UserRole},
        users::{self, DEFAULT_TIMEZONE, NewUser},
    },
    seed::{self, SeedError},
    serve,
};
use tracing_subscriber::EnvFilter;

/// Taskel server: REST API, MCP, OAuth and the ticket assistant.
#[derive(Debug, Parser)]
#[command(name = "taskel-server", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run the HTTP server (the default). Pending migrations are applied first.
    Serve,
    /// Apply pending database migrations and exit.
    Migrate,
    /// Create an administrator. The password comes from TASKEL_ADMIN_PASSWORD. Otherwise it is typed on the terminal with
    /// echo off, or read as one line of standard input when standard input is not a terminal.
    CreateAdmin {
        /// E-mail address of the administrator; it is the sign-in name.
        #[arg(long)]
        email: String,
        /// Display name of the administrator.
        #[arg(long)]
        name: String,
    },
    /// Fill an empty database with development accounts. Needs TASKEL_SEED_PASSWORD and a localhost TASKEL_PUBLIC_URL. With
    /// `--demo`, fill it with the demo data of a software company instead (TASKEL_DEMO_PASSWORD, or a generated password
    /// printed once), and print the sign-in addresses.
    Seed {
        /// Fill the database with the demo data (milestone M7-A) instead of the development accounts.
        #[arg(long)]
        demo: bool,
    },
    /// Create a personal token for a staff account and print it once on standard output, which carries nothing else.
    /// The token is the credential of the MCP endpoint and of the REST API.
    CreateToken {
        /// E-mail address of the active staff account that owns the token.
        #[arg(long)]
        email: String,
        /// Name of the token, as the settings page shows it: 1 to 80 characters.
        #[arg(long)]
        name: String,
        /// Days until the token expires: 1 to 365. Default 90.
        #[arg(long)]
        days: Option<i64>,
    },
}

/// Why a command did not complete. Its text is written to standard error.
#[derive(Debug, thiserror::Error)]
enum CommandError {
    #[error(transparent)]
    Startup(#[from] StartupError),
    #[error(transparent)]
    Seed(#[from] SeedError),
    #[error("{}", .0.describe())]
    App(#[from] AppError),
    #[error("cannot read the password: {0}")]
    Input(#[source] io::Error),
    #[error(
        "no password: set TASKEL_ADMIN_PASSWORD, or type or pipe the password on standard input"
    )]
    NoPassword,
}

#[tokio::main]
async fn main() -> ExitCode {
    // `.env` is a development convenience. Variables already set in the environment win.
    dotenvy::dotenv().ok();
    init_tracing();

    let command = Cli::parse().command.unwrap_or(Command::Serve);
    match run(command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("taskel-server: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run(command: Command) -> Result<(), CommandError> {
    let config = Config::from_env().map_err(StartupError::from)?;
    match command {
        Command::Serve => Ok(serve(config).await?),
        Command::Migrate => {
            let pool = connect_and_migrate(&config).await?;
            pool.close().await;
            tracing::info!("database migrations are up to date");
            Ok(())
        }
        Command::CreateAdmin { email, name } => run_create_admin(&config, email, name).await,
        Command::Seed { demo: false } => run_seed(&config).await,
        Command::Seed { demo: true } => run_seed_demo(&config).await,
        Command::CreateToken { email, name, days } => {
            run_create_token(&config, email, name, days).await
        }
    }
}

/// `create-admin`: an administrator with a password. The password is never printed.
async fn run_create_admin(
    config: &Config,
    email: String,
    name: String,
) -> Result<(), CommandError> {
    let password = match &config.admin_password {
        Some(password) => password.clone(),
        None => read_password_line()?,
    };
    let pool = connect_and_migrate(config).await?;
    let account = NewUser {
        email: email.clone(),
        name,
        kind: UserKind::Staff,
        role: UserRole::Admin,
        client_id: None,
        locale: Locale::Es,
        timezone: DEFAULT_TIMEZONE.to_owned(),
    };
    let id = users::bootstrap_with_password(&pool, account, &password, Utc::now()).await?;
    pool.close().await;
    println!("created the administrator {} ({id})", email.trim());
    Ok(())
}

/// `seed`: the development accounts. Their password is TASKEL_SEED_PASSWORD, which is never printed.
async fn run_seed(config: &Config) -> Result<(), CommandError> {
    let pool = connect_and_migrate(config).await?;
    let accounts = seed::run(&pool, config, Utc::now()).await?;
    pool.close().await;
    println!(
        "created {} development accounts, all with the password of TASKEL_SEED_PASSWORD:",
        accounts.len()
    );
    for account in accounts {
        println!("  {:<22} {}", account.email, seed::role_label(account.role));
    }
    Ok(())
}

/// `seed --demo`: the demo data of a software company (milestone M7-A). Standard output names the sign-in address and the
/// accounts; the password is printed only when it was generated, because a given one is already known to the operator.
async fn run_seed_demo(config: &Config) -> Result<(), CommandError> {
    let pool = connect_and_migrate(config).await?;
    let outcome = seed::demo::run(&pool, config, Utc::now()).await?;
    pool.close().await;
    let counts = outcome.counts;
    println!(
        "created the demo data: {} accounts, {} clients, {} projects, {} tasks, {} task comments, {} time entries, {} tickets, {} ticket messages ({} drafts), {} files, {} MCP calls",
        counts.users,
        counts.clients,
        counts.projects,
        counts.tasks,
        counts.task_comments,
        counts.time_entries,
        counts.tickets,
        counts.ticket_messages,
        counts.drafts,
        counts.attachments,
        counts.mcp_calls,
    );
    println!("sign in at {} with any of these accounts:", config.web_url);
    for account in &outcome.accounts {
        println!(
            "  {:<32} {:<14} {}",
            account.email,
            seed::role_label(account.role),
            account.name
        );
    }
    match &outcome.password {
        seed::demo::DemoPassword::Given => {
            println!("the password of all these accounts is the value of TASKEL_DEMO_PASSWORD");
        }
        seed::demo::DemoPassword::Generated(password) => {
            println!(
                "the password of all these accounts, generated for this run and shown once: {password}"
            );
        }
    }
    Ok(())
}

/// `create-token`: a personal token of an active staff account. The token is the only text on standard output, so a script
/// can capture it; the activity log records the creation.
async fn run_create_token(
    config: &Config,
    email: String,
    name: String,
    days: Option<i64>,
) -> Result<(), CommandError> {
    let pool = connect_and_migrate(config).await?;
    let request = CreateToken {
        name,
        expires_in_days: days,
    };
    let created = api_tokens::issue_for_operator(&pool, &email, request, Utc::now()).await?;
    pool.close().await;
    println!("{}", created.token);
    Ok(())
}

/// Reads the administrator's password. On a terminal it is typed with echo off: rpassword turns echo off on the terminal
/// itself (`/dev/tty`, or `CONIN$` on Windows), so the typed characters never show. Anywhere else, from a pipe or a file,
/// it is one line of standard input.
fn read_password_line() -> Result<String, CommandError> {
    let password = if io::stdin().is_terminal() {
        rpassword::prompt_password("Password for the administrator: ")
            .map_err(CommandError::Input)?
    } else {
        let mut line = String::new();
        io::stdin()
            .lock()
            .read_line(&mut line)
            .map_err(CommandError::Input)?;
        line.trim_end_matches(['\n', '\r']).to_owned()
    };
    if password.is_empty() {
        return Err(CommandError::NoPassword);
    }
    Ok(password)
}

fn init_tracing() {
    // sqlx reports the "migration table already exists" notice on every start; it is not news.
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,sqlx::postgres::notice=warn"));
    // Logs go to standard error. Standard output carries the results of the commands: `create-token` prints the token
    // there and nothing else, so a script can capture it.
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .init();
}
