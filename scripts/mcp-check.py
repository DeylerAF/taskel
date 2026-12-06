#!/usr/bin/env python3
"""Reads the JSON that the MCP Inspector CLI prints, for scripts/mcp.sh. Standard library only; run it with -I.

  mcp-check.py tools FILE               the tools list has the 25 tools of milestones M2, M3-0, M3-C and M4-B, each with a title and hints
  mcp-check.py closed-schema FILE TOOL  the input schema of TOOL refuses unknown fields and names no free-text field (M3-C)
  mcp-check.py prompts FILE             the prompts list has the three prompts of milestone M4-B, each with a description
  mcp-check.py ok FILE                  the tool answer is not a tool error
  mcp-check.py failed FILE              the tool answer is a tool error (a refused call)
  mcp-check.py get FILE PATH            prints the value at PATH (dotted keys, such as structuredContent.key)
  mcp-check.py equals FILE PATH VALUE   the value at PATH is VALUE, compared as text
  mcp-check.py absent FILE PATH         the answer has no value at PATH (a text field fenced under user_content, M3-0)
  mcp-check.py at-least FILE PATH N     the value at PATH is a whole number of at least N
  mcp-check.py rows-fenced FILE         every row of structuredContent.items names its label under user_content, not at the top level (M4-B)
  mcp-check.py contains FILE TEXT       the answer holds TEXT somewhere (the text of a prompt, for example)
  mcp-check.py lacks FILE TEXT          the answer holds no TEXT (a client without AI consent, for example)

Exit status 1 with a message on standard error when a check fails.
"""

import json
import sys

TOOLS = {
    "add_task_comment",
    "add_ticket_note",
    "create_task",
    "create_task_from_ticket",
    "delete_time_entry",
    "get_dashboard_summary",
    "get_me",
    "get_project",
    "get_task",
    "get_ticket",
    "get_ticket_report",
    "get_time_report",
    "list_clients",
    "list_projects",
    "list_team_members",
    "list_time_entries",
    "log_time",
    "reply_to_ticket",
    "search_tasks",
    "search_tickets",
    "start_timer",
    "stop_timer",
    "update_task",
    "update_ticket",
    "update_time_entry",
}

# The prompts of milestone M4-B (`server/src/mcp/prompts.rs`).
PROMPTS = {"daily_standup", "weekly_timesheet", "triage_new_tickets"}

# The text that a client or a person wrote in a ticket. No input schema of a tool that writes ticket text may name one of
# these, and update_ticket names none of them (milestone M3-C).
FREE_TEXT = {
    "title",
    "description",
    "steps_to_reproduce",
    "expected_behavior",
    "actual_behavior",
    "environment",
}


def fail(message):
    raise SystemExit(f"mcp-check: {message}")


def value_at(document, path):
    current = document
    for key in path.split("."):
        if not isinstance(current, dict) or key not in current:
            fail(f"the answer has no {path!r} (at {key!r})")
        current = current[key]
    return current


def check_tools(document):
    tools = document.get("tools")
    if not isinstance(tools, list):
        fail("the tools list is not a list")
    names = {tool.get("name") for tool in tools}
    if names != TOOLS:
        fail(f"tools differ: missing {sorted(TOOLS - names)}, extra {sorted(names - TOOLS)}")
    for tool in tools:
        hints = tool.get("annotations") or {}
        if not hints.get("title"):
            fail(f"{tool['name']} has no title")
        for hint in ("readOnlyHint", "destructiveHint", "idempotentHint"):
            if not isinstance(hints.get(hint), bool):
                fail(f"{tool['name']} has no {hint}")


def check_prompts(document):
    prompts = document.get("prompts")
    if not isinstance(prompts, list):
        fail("the prompts list is not a list")
    names = {prompt.get("name") for prompt in prompts}
    if names != PROMPTS:
        fail(f"prompts differ: missing {sorted(PROMPTS - names)}, extra {sorted(names - PROMPTS)}")
    for prompt in prompts:
        if not prompt.get("description"):
            fail(f"{prompt['name']} has no description")


def check_rows_fenced(document):
    items = value_at(document, "structuredContent.items")
    if not isinstance(items, list) or not items:
        fail("the report holds no rows")
    for row in items:
        if "label" in row:
            fail(f"a row names its label at the top level: {json.dumps(row)[:300]}")
        fenced = row.get("user_content")
        if not isinstance(fenced, dict) or "label" not in fenced:
            fail(f"a row has no label under user_content: {json.dumps(row)[:300]}")
        if not row.get("user_content_notice"):
            fail(f"a row has no user_content_notice: {json.dumps(row)[:300]}")


def check_closed_schema(document, tool_name):
    tools = document.get("tools")
    if not isinstance(tools, list):
        fail("the tools list is not a list")
    tool = next((item for item in tools if item.get("name") == tool_name), None)
    if tool is None:
        fail(f"{tool_name} is not in the tools list")
    schema = tool.get("inputSchema") or {}
    if schema.get("additionalProperties") is not False:
        fail(f"{tool_name} does not refuse unknown fields in its schema")
    free_text = sorted(set(schema.get("properties") or {}) & FREE_TEXT)
    if free_text:
        fail(f"{tool_name} has input fields for free text: {free_text}")


def main(argv):
    if len(argv) < 3:
        raise SystemExit(__doc__)
    command, file_name = argv[1], argv[2]
    with open(file_name, encoding="utf-8") as handle:
        document = json.load(handle)
    # The Inspector wraps the MCP answer in one `result` object.
    if isinstance(document, dict) and isinstance(document.get("result"), dict):
        document = document["result"]

    if command == "tools":
        check_tools(document)
    elif command == "prompts":
        check_prompts(document)
    elif command == "rows-fenced":
        check_rows_fenced(document)
    elif command == "contains":
        if argv[3] not in json.dumps(document, ensure_ascii=False):
            fail(f"the answer does not hold {argv[3]!r}: {json.dumps(document)[:500]}")
    elif command == "lacks":
        if argv[3] in json.dumps(document, ensure_ascii=False):
            fail(f"the answer holds {argv[3]!r}, which must stay out of it")
    elif command == "closed-schema":
        check_closed_schema(document, argv[3])
    elif command == "ok":
        if document.get("isError") is True:
            fail(f"the tool answered a tool error: {json.dumps(document)[:500]}")
    elif command == "failed":
        if document.get("isError") is not True:
            fail(f"the tool answered a result, and a refusal was expected: {json.dumps(document)[:500]}")
    elif command == "get":
        value = value_at(document, argv[3])
        print(value if isinstance(value, str) else json.dumps(value))
    elif command == "equals":
        value = value_at(document, argv[3])
        if str(value) != argv[4]:
            fail(f"{argv[3]} is {value!r}, expected {argv[4]!r}")
    elif command == "at-least":
        value = value_at(document, argv[3])
        if not isinstance(value, int) or isinstance(value, bool) or value < int(argv[4]):
            fail(f"{argv[3]} is {value!r}, expected at least {argv[4]}")
    elif command == "absent":
        current = document
        for key in argv[3].split("."):
            if not isinstance(current, dict) or key not in current:
                break
            current = current[key]
        else:
            fail(f"the answer has {argv[3]!r}, which must be fenced under user_content")
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv)
