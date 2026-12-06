# scripts/lib/mcp-claude-cli.sh: how the gate starts the Claude Code CLI for scripts/mcp.sh claude. It is sourced, never run.
#
# The CLI must use its own sign-in. An API key in the environment would be used instead of it, so the key variables are
# removed from the CLI's environment (milestone M3-0, carried over from M2). The session variables of an enclosing Claude Code
# session are removed too, so the CLI does not inherit another session.
claude_cli() {
  env -u CLAUDECODE -u CLAUDE_CODE_ENTRYPOINT -u ANTHROPIC_API_KEY -u ANTHROPIC_AUTH_TOKEN claude "$@"
}
