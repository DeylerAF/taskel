//! `taskel-standin --port <PORT>`: serves the stand-in of the model providers on 127.0.0.1 until Ctrl+C. Port 0 picks a free
//! port. The first line on standard output is `listening on http://127.0.0.1:PORT`, so a script can read the port. Every Messages
//! request is answered by its content (`reply_for_request`), which is what the e2e suite of the gates relies on.

use std::{
    io::{self, Write},
    net::{Ipv4Addr, SocketAddr},
    process::ExitCode,
};

use clap::Parser;
use taskel_standin::StandIn;

/// The stand-in of the model providers for the gates. It listens on 127.0.0.1 only.
#[derive(Debug, Parser)]
#[command(name = "taskel-standin", version, about)]
struct Cli {
    /// Port on 127.0.0.1. 0 picks a free port.
    #[arg(long, default_value_t = 0)]
    port: u16,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let bind = SocketAddr::from((Ipv4Addr::LOCALHOST, cli.port));
    let standin = match StandIn::start_answering_requests(bind).await {
        Ok(standin) => standin,
        Err(err) => {
            eprintln!("taskel-standin: {err}");
            return ExitCode::FAILURE;
        }
    };
    println!("listening on {}", standin.base_url());
    let _ = io::stdout().flush();
    if let Err(err) = tokio::signal::ctrl_c().await {
        eprintln!("taskel-standin: cannot wait for Ctrl+C: {err}");
        return ExitCode::FAILURE;
    }
    drop(standin);
    ExitCode::SUCCESS
}
