# M1 follow-ups

Small items approved by the owner on 2026-11-13, to be done right after the M1 workflow and before M2 starts.

Status: all five items are done in part M2-0 (the commits of M2-0 and their decisions are in
`docs/milestones/M2-work-and-mcp.md`, section Decisions).

1. **README**: document `taskel-server create-admin` and `seed` (what they create, the variables they read),
   and the `e2e`, `desktop` and `audit` gate parts.
2. **`Cache-Control: no-store`** on every response that carries a credential: `LoginResponse`, `CreatedToken`,
   `CreatedUser` and `{invite_url}` responses, and the invite accept response. Add a test.
3. **Gate part `audit`** (opt-in): `pnpm audit --prod` and `cargo audit` (installed for the user at
   `~/.cargo/bin/cargo-audit`; the step must say clearly when the binary is missing instead of failing obscurely).
   - `cargo audit` on 2026-11-13: 516 crates, one advisory, `RUSTSEC-2026-0459` in `libsqlite3-sys 0.37.0`. That
     crate is only a lockfile entry of sqlx's optional SQLite driver: it is **not compiled** (sqlx runs with
     `default-features = false` and only `postgres`; `cargo tree -i libsqlite3-sys --workspace` prints nothing).
     Add `.cargo/audit.toml` ignoring that advisory with this reason in a comment, and make the `audit` step fail
     if `cargo tree -i libsqlite3-sys --workspace` ever prints a dependency path.
   - Two warnings come from Tauri's GTK stack on Linux and have no fix on our side: `glib 0.18.5`
     (`RUSTSEC-2024-0429`, unsound) and `proc-macro-error 1.0.4` (`RUSTSEC-2024-0370`, unmaintained). Record them
     in SPEC section 5 as known and upstream.
4. **Local `.env`**: add `TASKEL_WEB_URL=http://localhost:3000` when the file lacks it (it is git-ignored and predates
   the variable), so invite links point at the dev web app.
5. Anything the M1 verifier or the security review left open that is cheap and safe to close.
