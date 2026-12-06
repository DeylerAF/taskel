//! `create-admin` reads a password typed on a terminal with echo off (SPEC section 2, milestone M2-0). The test runs the real
//! command on a pseudo-terminal, waits until the terminal stops echoing, types the password and checks that the terminal
//! never showed it. Unix only: the terminal is a pseudo-terminal of the operating system.

use std::{
    fs::File,
    io::{Read, Write},
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    os::unix::process::CommandExt,
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

use axum::http::StatusCode;
use sqlx::PgPool;

use crate::common::{app, seed};

const EMAIL: &str = "terminal@taskel.test";
/// The password the test types. It passes the rules of a password a person chooses.
const TYPED_PASSWORD: &str = "terminal password 1";
/// How long the terminal may keep echoing after the command has started before the test gives up.
const ECHO_TIMEOUT: Duration = Duration::from_secs(20);
/// How long the command may run after the password was typed.
const EXIT_TIMEOUT: Duration = Duration::from_secs(60);

/// A pseudo-terminal: the test keeps the master, and the slave becomes the terminal of the command.
struct Terminal {
    master: OwnedFd,
    slave: OwnedFd,
}

fn open_terminal() -> Terminal {
    let mut master: libc::c_int = -1;
    let mut slave: libc::c_int = -1;
    // SAFETY: openpty writes one descriptor to each pointer when it returns 0. The name, termios and window size are
    // optional, so null pointers are allowed.
    let status = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(status, 0, "openpty: {}", std::io::Error::last_os_error());
    // SAFETY: both descriptors are new and owned by nothing else.
    unsafe {
        Terminal {
            master: OwnedFd::from_raw_fd(master),
            slave: OwnedFd::from_raw_fd(slave),
        }
    }
}

/// Whether the terminal echoes the characters typed on it.
fn echoes(slave: RawFd) -> bool {
    let mut settings = std::mem::MaybeUninit::<libc::termios>::uninit();
    // SAFETY: tcgetattr fills the structure when it returns 0, and that is checked before the structure is read.
    let status = unsafe { libc::tcgetattr(slave, settings.as_mut_ptr()) };
    assert_eq!(status, 0, "tcgetattr: {}", std::io::Error::last_os_error());
    // SAFETY: the call above succeeded, so the structure is initialised.
    let settings = unsafe { settings.assume_init() };
    settings.c_lflag & libc::ECHO != 0
}

/// The command, with the terminal as its standard input and its controlling terminal, as a shell gives a person's
/// command its terminal.
fn spawn_create_admin(terminal: &Terminal, database_url: &str) -> Child {
    let standard_input = terminal
        .slave
        .try_clone()
        .expect("the terminal can be shared");
    let mut command = Command::new(env!("CARGO_BIN_EXE_taskel-server"));
    command
        .args(["create-admin", "--email", EMAIL, "--name", "Terminal Admin"])
        // An empty value counts as unset, and it keeps a `.env` file from supplying a password.
        .env("TASKEL_ADMIN_PASSWORD", "")
        .env("DATABASE_URL", database_url)
        .stdin(Stdio::from(standard_input))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // SAFETY: between fork and exec only setsid and ioctl run, and both are async-signal-safe. The command gets a session
    // of its own, and the terminal on its standard input becomes its controlling terminal, so /dev/tty opens it.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    command.spawn().expect("the command starts")
}

/// Kills the command when the test ends early, so a failed test leaves no process waiting for input.
struct KillOnDrop(Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Waits until the terminal stops echoing. The command turns echo off just before it reads the password, so the test
/// types only after that, and the characters cannot appear on the screen while they are typed.
fn wait_until_no_echo(terminal: &Terminal, command: &mut Child) {
    let started = Instant::now();
    while echoes(terminal.slave.as_raw_fd()) {
        if let Some(status) = command.try_wait().expect("the command status") {
            panic!("the command ended before it turned echo off: {status}");
        }
        assert!(
            started.elapsed() < ECHO_TIMEOUT,
            "the password prompt kept the terminal echoing, so the password would show on screen"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn wait_for_exit(command: &mut Child) -> ExitStatus {
    let started = Instant::now();
    loop {
        if let Some(status) = command.try_wait().expect("the command status") {
            return status;
        }
        assert!(
            started.elapsed() < EXIT_TIMEOUT,
            "create-admin did not finish"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// The database of the test, under the same server as `DATABASE_URL`, as the command needs it.
fn database_url_of(pool: &PgPool) -> String {
    let base = std::env::var("DATABASE_URL").expect("the database tests need DATABASE_URL");
    let options = pool.connect_options();
    let database = options
        .get_database()
        .expect("the test database has a name");
    let (server, _) = base
        .rsplit_once('/')
        .expect("DATABASE_URL names a database");
    format!("{server}/{database}")
}

#[sqlx::test(migrations = "./migrations")]
async fn create_admin_reads_the_password_from_the_terminal_with_echo_off(pool: PgPool) {
    let database_url = database_url_of(&pool);
    let terminal = open_terminal();
    let mut typing = File::from(
        terminal
            .master
            .try_clone()
            .expect("the terminal can be shared"),
    );
    let mut reading = File::from(
        terminal
            .master
            .try_clone()
            .expect("the terminal can be shared"),
    );
    // Everything the terminal shows is read until the command has gone and the slave is closed (end of file on Linux is
    // an I/O error there, which ends the loop as well).
    let shown = thread::spawn(move || {
        let mut output = Vec::new();
        let _ = reading.read_to_end(&mut output);
        output
    });

    let mut command = KillOnDrop(spawn_create_admin(&terminal, &database_url));
    wait_until_no_echo(&terminal, &mut command.0);
    typing
        .write_all(format!("{TYPED_PASSWORD}\n").as_bytes())
        .expect("the password is typed");
    let status = wait_for_exit(&mut command.0);

    let mut stdout = String::new();
    command
        .0
        .stdout
        .take()
        .expect("standard output is piped")
        .read_to_string(&mut stdout)
        .expect("standard output is read");
    let mut stderr = String::new();
    command
        .0
        .stderr
        .take()
        .expect("standard error is piped")
        .read_to_string(&mut stderr)
        .expect("standard error is read");
    assert!(
        status.success(),
        "create-admin failed: {status}\nstdout: {stdout}\nstderr: {stderr}"
    );
    drop(command);
    drop(typing);
    drop(terminal);
    let shown = String::from_utf8_lossy(&shown.join().expect("the reader ran")).into_owned();

    assert!(
        stdout.contains("created the administrator"),
        "stdout: {stdout}"
    );
    assert!(
        shown.contains("Password for the administrator"),
        "the prompt goes to the terminal: {shown:?}"
    );
    assert!(
        !shown.contains(TYPED_PASSWORD),
        "the terminal showed the typed password: {shown:?}"
    );
    let signed_in = seed::attempt_sign_in(&app(pool), EMAIL, TYPED_PASSWORD).await;
    assert_eq!(signed_in.status, StatusCode::OK, "{}", signed_in.text());
}

/// Without a terminal the password is one line of standard input, as before: a pipe still works, and the line is not
/// shown anywhere, because nothing is printed for it.
#[sqlx::test(migrations = "./migrations")]
async fn create_admin_still_reads_a_piped_line(pool: PgPool) {
    const PIPED_EMAIL: &str = "piped@taskel.test";
    const PIPED_PASSWORD: &str = "piped password 1";
    let database_url = database_url_of(&pool);
    let mut command = Command::new(env!("CARGO_BIN_EXE_taskel-server"))
        .args([
            "create-admin",
            "--email",
            PIPED_EMAIL,
            "--name",
            "Piped Admin",
        ])
        .env("TASKEL_ADMIN_PASSWORD", "")
        .env("DATABASE_URL", &database_url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the command starts");
    let mut standard_input = command.stdin.take().expect("standard input is piped");
    standard_input
        .write_all(format!("{PIPED_PASSWORD}\n").as_bytes())
        .expect("the line is written");
    drop(standard_input);
    let output = command.wait_with_output().expect("the command ends");
    assert!(
        output.status.success(),
        "create-admin failed: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let signed_in = seed::attempt_sign_in(&app(pool), PIPED_EMAIL, PIPED_PASSWORD).await;
    assert_eq!(signed_in.status, StatusCode::OK, "{}", signed_in.text());
}
