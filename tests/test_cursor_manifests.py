"""Cursor's schemas refuse a manifest that has a field they do not list.

The field lists are copied by hand from `schemas/` in https://github.com/cursor/plugins at
48669ee2. No test fetches that repository, so compare them again when a manifest needs a new field.
"""

import json
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent

MARKETPLACE = {"name", "owner", "metadata", "plugins"}
MARKETPLACE_ENTRY = {"name", "source", "description", "minClientVersions"}
PERSON = {"name", "email"}
PLUGIN = {
    "name",
    "displayName",
    "description",
    "version",
    "minClientVersions",
    "author",
    "publisher",
    "homepage",
    "repository",
    "license",
    "logo",
    "keywords",
    "category",
    "tags",
    "commands",
    "agents",
    "skills",
    "rules",
    "hooks",
    "variables",
    "mcpServers",
}


def load(path: Path) -> dict[str, Any]:
    document: dict[str, Any] = json.loads(path.read_text(encoding="utf-8"))
    return document


def test_the_marketplace_has_only_fields_that_cursor_accepts() -> None:
    marketplace = load(ROOT / ".cursor-plugin/marketplace.json")
    assert marketplace.keys() - MARKETPLACE == set()
    assert marketplace["owner"].keys() - PERSON == set()
    for entry in marketplace["plugins"]:
        assert entry.keys() - MARKETPLACE_ENTRY == set()


def test_each_marketplace_entry_leads_to_a_plugin_that_cursor_accepts() -> None:
    entries = load(ROOT / ".cursor-plugin/marketplace.json")["plugins"]
    assert entries
    for entry in entries:
        plugin = load(ROOT / entry["source"] / ".cursor-plugin/plugin.json")
        assert plugin.keys() - PLUGIN == set()
        assert plugin["author"].keys() - PERSON == set()
        assert plugin["name"] == entry["name"]
