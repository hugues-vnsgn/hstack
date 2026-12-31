from __future__ import annotations

import argparse
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from typing import Optional

SKILL = Path(__file__).resolve().parents[1]
EFFORTS = ("low", "medium", "high", "xhigh", "max")
ALIASES = {"opus": "claude-opus-5-6", "sonnet": "claude-sonnet-5-6", "haiku": "claude-haiku-5-5",
           "fable": "claude-fable-5-2"}
OFF_ANTHROPIC = ("CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY")
OTHER_CLIS = ("codex", "gemini", "cursor-agent", "opencode")
VENDORS = (("claude-", "Anthropic"), ("gemini-", "Google"))
PARENT_VENDORS = ((re.compile("claude|opus|sonnet|haiku|fable", re.I), "Anthropic"), (re.compile("gemini", re.I), "Google"))
SLUG = re.compile(r"^(claude-[a-z]+(-\d+)+|gemini-4-[a-z]+)$")
AGY_ID = re.compile(r"^(gemini-4-[a-z]+)-(low|medium|high|xhigh)$")
ROLE_LINE = re.compile(r"^([a-z][a-z, -]+): (.+)$", re.M)
PANELS = ("arena runners", "arena cross-judge pool", "interrogate reviewers")
BUILDERS = ("feature, refactoring", "bug-fix", "perf-issue", "hillclimb")
REVIEWS = ("interrogate reviewers", "arena cross-judge pool")
AGENT_TOOL, AGY, ORCA_CLAUDE, ORCA_AGY = "the agent tool", "agy", "orca --agent claude", "orca --agent antigravity"
CLAUDE_CLI = "claude CLI"
OMP = "omp"
PARENT = "the parent model"
ORCA_AGENTS = {"claude": (ORCA_CLAUDE, "claude-"), "antigravity": (ORCA_AGY, "gemini-4-")}
ROUTES = {
    "plain": ((AGENT_TOOL, ""), (AGY, "gemini-4-")),
    "pane": ((AGENT_TOOL, ""), (AGY, "gemini-4-")),
    "chat": ((AGENT_TOOL, ""), (AGY, "gemini-4-")),
    "bot": ((ORCA_CLAUDE, "claude-"), (ORCA_AGY, "gemini-4-")),
}
HOST_ROUTES = {
    "antigravity": ((AGENT_TOOL, "gemini-4-"), (AGY, "gemini-4-"), (CLAUDE_CLI, "claude-")),
    "omp": ((AGY, "gemini-4-"), (CLAUDE_CLI, "claude-")),
}
HOST_NAMES = {"antigravity": "Antigravity", "omp": "omp"}
TIMEOUT_S = 60


def routes(found: dict) -> tuple:
    host = found.get("host")
    return HOST_ROUTES[host] if host and found["context"] != "bot" else ROUTES[found["context"]]


def context(env) -> str:
    return load_worker().orca_place(env) or "plain"


def vendor(model: str) -> Optional[str]:
    """The model's vendor. For an omp id of a vendor that hStack has no name for, its family, such as deepseek."""
    name = model.rsplit("/", 1)[-1]
    known = next((vendor for prefix, vendor in VENDORS if name.startswith(prefix)), None)
    return known or (family(name) if "/" in model else None)


def family(name: str) -> str:
    return re.split(r"[-:.\d]", name.lower(), maxsplit=1)[0] or name


def home_vendor(parent: Optional[str]) -> Optional[str]:
    """The parent chat's vendor, however its host writes the model, or the model's family when hStack knows none."""
    if not parent:
        return None
    model = parent.rsplit("/", 1)[-1]
    known = next((name for pattern, name in PARENT_VENDORS if pattern.search(model)), None)
    return known or family(model)


def run(argv: list) -> tuple:
    path = shutil.which(argv[0])
    if path is None:
        return None, f"{argv[0]} is not on PATH"
    try:
        done = subprocess.run([path, *argv[1:]], stdin=subprocess.DEVNULL, capture_output=True,
                              encoding="utf-8", errors="replace", timeout=TIMEOUT_S)
    except (OSError, subprocess.TimeoutExpired) as error:
        return None, f"{' '.join(argv)} failed: {type(error).__name__}"
    if done.returncode != 0:
        return None, f"{' '.join(argv)} exited {done.returncode}"
    return done.stdout, ""


def by_model(pairs) -> dict:
    models: dict = {}
    for model, effort in pairs:
        models.setdefault(model, []).append(effort)
    return {model: sorted(efforts, key=EFFORTS.index) for model, efforts in models.items()}


def agent_tool(models: list, efforts: Optional[list], env, labels: dict) -> dict:
    found, notes = by_model(labels[name] for name in models if name in labels), []
    for name in models:
        if name in labels:
            continue
        model = ALIASES.get(name, name)
        if name in ALIASES:
            family = name.upper()
            pinned = env.get(f"ANTHROPIC_DEFAULT_{family}_MODEL")
            off = [variable for variable in OFF_ANTHROPIC if env.get(variable)]
            if off:
                notes.append(f"{name} is not counted as {model}: {off[0]} is set, so the alias names another model")
                continue
            if pinned and pinned != model:
                notes.append(f"{name} is not counted as {model}: ANTHROPIC_DEFAULT_{family}_MODEL names {pinned}")
                continue
        found[model] = list(efforts or EFFORTS)
    return {"route": AGENT_TOOL, "models": found, "error": "", "notes": notes}


def agy() -> tuple:
    """agy's source, and the (model, effort) behind each name that Antigravity's own agent tool lists."""
    out, error = run(["agy", "models"])
    labels = {}
    for line in (out or "").splitlines():
        name, _, label = line.partition("\t")
        match = AGY_ID.match(name.strip())
        if match:
            labels[label.strip() or name] = match.groups()
    return {"route": AGY, "models": by_model(labels.values()), "error": error, "notes": []}, labels


def orca_json(argv: list) -> tuple:
    out, error = run(["orca", *argv, "--json"])
    if error:
        return None, error
    try:
        reply = json.loads(out)
    except ValueError:
        return None, f"orca {' '.join(argv)} printed no JSON"
    if not isinstance(reply, dict) or not reply.get("ok"):
        code = (reply.get("error") or {}).get("code") if isinstance(reply, dict) else None
        return None, f"orca {' '.join(argv)} returned {code or 'an error'}"
    return reply.get("result") or {}, ""


def orca() -> tuple:
    result, error = orca_json(["agent", "installed"])
    if error:
        return {"agents": [], "error": error}, []
    agents = [{"id": agent.get("id"), "default": bool(agent.get("default"))} for agent in result.get("agents") or []]
    sources = []
    for agent in agents:
        if agent["id"] not in ORCA_AGENTS:
            continue
        route, family = ORCA_AGENTS[agent["id"]]
        listing, error = orca_json(["agent", "models", "--agent", agent["id"]])
        models = {}
        for entry in (listing or {}).get("models") or []:
            model = entry.get("id") or ""
            efforts = [effort.get("value") for effort in entry.get("efforts") or [] if effort.get("value") in EFFORTS]
            if SLUG.match(model) and model.startswith(family) and efforts:
                models[model] = efforts
        sources.append({"route": route, "models": models, "error": error, "notes": []})
    return {"agents": agents, "error": ""}, sources


def host_filter(source: dict, host: str) -> None:
    family = dict(HOST_ROUTES[host]).get(source["route"])
    if family is None:
        return
    for model in [model for model in source["models"] if not model.startswith(family)]:
        del source["models"][model]
        source["notes"].append(f"{model} is not counted for {source['route']}: in {HOST_NAMES[host]} it starts only {family}* ids")


def claude_cli() -> dict:
    path = shutil.which("claude")
    error = "" if path else "claude is not on PATH"
    return {"route": CLAUDE_CLI, "models": {}, "error": error, "notes": [], "path": path}


def omp_models(named: set, search: Optional[str]) -> dict:
    """What omp lists for the models that the roles name, and for the ones the user searches for."""
    source = {"route": OMP, "models": {}, "error": "", "notes": [], "path": shutil.which("omp")}
    if not named and not search:
        return source
    out, source["error"] = run(["omp", "models", "--json"])
    worker = load_worker()
    try:
        for entry in json.loads(out)["models"] if out else []:
            model = entry["selector"]
            asked = model in named or (search and search.lower() in model.lower())
            if asked and not worker.model_not_for_omp(model):
                source["models"][model] = [e for e in entry.get("thinking") or worker.EFFORTS if e in worker.EFFORTS]
    except (ValueError, KeyError, TypeError):
        source["error"] = "omp models --json printed another shape than expected"
    return source


def other_clis() -> list:
    return [{"name": name, "path": shutil.which(name)} for name in OTHER_CLIS if shutil.which(name)]


def detect(models: list, efforts: Optional[list], env=None, host: Optional[str] = None,
           omp_named: frozenset = frozenset(), omp_search: Optional[str] = None) -> dict:
    env = os.environ if env is None else env
    where = context(env)
    local, labels = agy()
    sources = [agent_tool(models, efforts, env, labels if host else {}), local]
    if host:
        if where != "bot":
            host_filter(sources[0], host)
        sources.append(claude_cli())
    orca_agents = None
    if where != "plain":
        orca_agents, orca_sources = orca()
        sources += orca_sources
    found = {"context": where, **({"host": host} if host else {})}
    if where != "bot" and (omp_named or omp_search or shutil.which("omp")):
        sources.append(omp_models(omp_named, omp_search))
    running = {OMP, *(route for route, _ in routes(found))}
    for source in sources:
        source["runs_here"] = source["route"] in running
    if where == "bot":
        check_orca_against_agy(sources)
    return {**found, "sources": sources, "orca": orca_agents, "other_clis": other_clis()}


def source_for(sources: list, route: str) -> Optional[dict]:
    return next((s for s in sources if s["route"] == route), None)


def check_orca_against_agy(sources: list) -> None:
    local, listed = source_for(sources, AGY), source_for(sources, ORCA_AGY)
    if listed is None:
        return
    if local["error"]:
        listed["notes"].append("unverified: agy models unreadable, so Orca's list stands")
        return
    for model, efforts in listed["models"].items():
        missing = [effort for effort in efforts if effort not in local["models"].get(model, ())]
        if missing:
            listed["notes"].append(f"{model} at {', '.join(missing)}: Orca lists it, `agy models` does not")


def parse_roles(text: str) -> dict:
    roles = {}
    for role, value in ROLE_LINE.findall("\n".join(line for line in text.splitlines() if not line.startswith("#"))):
        seats = value.split(", ") if role in PANELS else [value]
        roles[role] = [[split_alternative(alternative) for alternative in seat.split(" or ")] for seat in seats]
    return roles


def split_alternative(text: str) -> tuple:
    words = text.split()
    return (words[0], words[-1]) if len(words) > 1 else (text.strip(), "")


def default_roles() -> str:
    return (SKILL / "SKILL.md").read_text(encoding="utf-8").split("### 5.", 1)[1].split("```", 2)[1]


def omp_route(model: str, effort: str, found: dict) -> tuple:
    refused, source = load_worker().model_not_for_omp(model), source_for(found["sources"], OMP)
    if refused:
        return None, refused
    if source is None:
        return None, "an Orca bot chat starts no worker through omp"
    if source["error"]:
        return None, source["error"]
    if model not in source["models"]:
        return None, "omp models does not list it"
    offered = source["models"][model]
    return (OMP, "billed per token by its provider") if effort in offered else (
        None, f"not offered at {effort}: omp offers {', '.join(offered)}")


def route_for(model: str, effort: str, found: dict) -> tuple:
    if "/" in model:
        return omp_route(model, effort, found)
    for route, family in routes(found):
        source = source_for(found["sources"], route)
        if route == CLAUDE_CLI and model.startswith(family):
            if source["error"]:
                return None, f"{source['error']}, and only the claude CLI starts a claude-* model here"
            listed = source_for(found["sources"], ORCA_CLAUDE)
            verified = listed and effort in listed["models"].get(model, ())
            return route, "" if verified else "unverified: the claude CLI lists no models"
        if not (source and model.startswith(family) and effort in source["models"].get(model, ())):
            continue
        if route != ORCA_AGY:
            return route, ""
        local = source_for(found["sources"], AGY)
        if local["error"]:
            return route, "unverified: agy models unreadable"
        if effort in local["models"].get(model, ()):
            return route, ""
        return None, "Orca lists it, `agy models` does not"
    listed = [s for s in found["sources"] if model in s["models"]]
    exact = [s["route"] for s in listed if effort in s["models"][model]]
    if exact:
        return None, f"only {' and '.join(exact)} lists it, and that route does not start workers here"
    if listed:
        offers = ", ".join(f"{s['route']} offers {', '.join(s['models'][model])}" for s in listed)
        return None, f"not offered at {effort}: {offers}"
    return None, "not detected"


def show_seat(alternatives: list, found: dict) -> dict:
    lines = []
    for model, effort in alternatives:
        route, reason = (PARENT, "") if model == "inherit-parent" else route_for(model, effort, found)
        lines.append({"model": model, "effort": effort, "route": route, "reason": reason})
    first = next((line for line in lines if line["route"]), None)
    runs = first or {"model": "inherit-parent", "effort": alternatives[0][1], "route": PARENT, "reason": ""}
    return {"lines": lines, "runs": runs, "fallbacks": [line for line in lines if line is not first]}


def vendors_here(found: dict) -> list:
    running = [s for s in found["sources"] if s["runs_here"]]
    listed = {vendor(model) for s in running for model, efforts in s["models"].items()
              if any(route_for(model, effort, found)[0] for effort in efforts)}
    if any(s["route"] == CLAUDE_CLI and not s["error"] for s in running):
        listed.add("Anthropic")
    return sorted(listed - {None})


def run_order(role: str, alternatives: list, host: Optional[str]) -> list:
    if host != "antigravity" or role in PANELS:
        return alternatives
    own = iter(sorted((a for a in alternatives if "/" not in a[0]), key=lambda a: not a[0].startswith("gemini-4-")))
    return [a if "/" in a[0] else next(own) for a in alternatives]


def seat_vendor(seat: dict) -> Optional[str]:
    return vendor(seat["runs"]["model"])


def same_vendor_flags(table: dict, found: dict, parent: Optional[str], cache: dict) -> list:
    here = vendors_here(found)
    flags = []
    for builder in BUILDERS:
        if builder not in table:
            continue
        own = seat_vendor(table[builder][0]) or home_vendor(parent)
        for line in REVIEWS:
            if line not in table:
                continue
            seats = table[line]
            if any(seat_vendor(seat) not in (None, own) for seat in seats):
                continue
            flag = {"builder": builder, "vendor": own, "line": line,
                    "same": [n for n, seat in enumerate(seats, 1) if seat_vendor(seat) == own], "offer": None}
            if len(here) < 2:
                flag["note"] = "The check cannot run on another vendor here."
            else:
                flag["offer"] = move_offer(seats, own, cache)
                flag["note"] = "" if flag["offer"] else "No seat holds an alternative on another vendor that runs here."
            flags.append(flag)
    return flags


def move_offer(seats: list, own: Optional[str], cache: dict) -> Optional[dict]:
    for number, seat in enumerate(seats, 1):
        other = next((line for line in seat["lines"] if line["route"] and vendor(line["model"]) not in (None, own)), None)
        if other:
            order = [other] + [line for line in seat["lines"] if line is not other]
            quota = read_quota(other["model"], other["effort"], cache) if other["route"] in (AGY, ORCA_AGY) else None
            return {"seat": number, "value": " or ".join(alternative(line) for line in order), "quota": quota}
    return None


def load_worker():
    spec = importlib.util.spec_from_file_location("hstack_worker", SKILL.parents[1] / "adapters/worker.py")
    worker = importlib.util.module_from_spec(spec)
    writes, sys.dont_write_bytecode = sys.dont_write_bytecode, True
    try:
        spec.loader.exec_module(worker)
    finally:
        sys.dont_write_bytecode = writes
    return worker


def read_quota(model: str, effort: str, cache: dict) -> dict:
    if "worker" not in cache:
        cache["worker"] = load_worker()
        try:
            cache["usage"] = cache["worker"].read_usage()
        except (OSError, ValueError, subprocess.TimeoutExpired) as error:
            cache["error"] = f"agy usage unreadable: {type(error).__name__}"
    if "error" in cache:
        return {"check": "unreadable", "reason": cache["error"], "buckets": []}
    return cache["worker"].check_quota(f"{model}-{effort}", cache["usage"])


def listed_seats(shown: dict, parent: Optional[str], cache: dict) -> list:
    home = home_vendor(parent)
    listed = []
    for role, role_seats in shown.items():
        for number, seat in enumerate(role_seats, 1):
            runs = seat["runs"]
            other = home is not None and seat_vendor(seat) not in (None, home)
            if role not in REVIEWS and not other:
                continue
            entry = {"role": role, "seat": number if role in PANELS else None, "model": runs["model"],
                     "effort": runs["effort"], "vendor": seat_vendor(seat), "route": runs["route"],
                     "reason": runs["reason"], "second_vendor": other, "quota": None}
            if runs["route"] in (AGY, ORCA_AGY):
                entry["quota"] = read_quota(runs["model"], runs["effort"], cache)
            listed.append(entry)
    return listed


def report(found: dict, roles_text: str, parent: Optional[str]) -> dict:
    table = parse_roles(roles_text)
    shown = {role: [show_seat(run_order(role, seat, found.get("host")), found) for seat in role_seats]
             for role, role_seats in table.items()}
    cache: dict = {}
    return {**found, "parent": parent, "vendors_here": vendors_here(found), "roles": shown,
            "flags": same_vendor_flags(shown, found, parent, cache), "seats": listed_seats(shown, parent, cache)}


def alternative(line: dict) -> str:
    return f"{line['model']} {line['effort']}"


def where(line: dict) -> str:
    if line["route"] == PARENT:
        text = "on the parent model"
    elif line["route"] == AGENT_TOOL:
        text = "on the agent tool"
    else:
        text = f"through {line['route']}"
    return text + (f" ({line['reason']})" if line["reason"] else "")


def quota_text(quota: dict) -> str:
    if quota.get("check") in ("ok", "exhausted"):
        buckets = ", ".join(f"{b['id']} {round(b['remaining_fraction'] * 100)}% left, resets {b['reset_time']}"
                            for b in quota["buckets"])
        return f"{quota['group']} quota: {buckets}"
    return f"Quota: {quota['reason']}"


def render(full: dict) -> str:
    names = {"plain": "no Orca variable", "pane": "an Orca pane", "chat": "an Orca chat", "bot": "an Orca bot"}
    out = ["## CLIs found", f"- context: {names[full['context']]}"]
    if full.get("host"):
        out.append(f"- host: {HOST_NAMES[full['host']]}")
    claude_start = ("through worker.py with harness claude" if full["context"] == "plain" else
                    "in its own Orca terminal, or for a code review through worker.py")
    for source in full["sources"]:
        state = "runs here" if source["runs_here"] else "listed only, no start here"
        models = "; ".join(f"{model} at {', '.join(efforts)}" for model, efforts in source["models"].items())
        if source["route"] == CLAUDE_CLI and not source["error"]:
            models = f"claude at {source['path']}" + (f". Any claude-* id starts {claude_start}, "
                                                     "unverified unless Orca's claude agent lists it" if source["runs_here"] else "")
        if source["route"] == OMP and not source["error"]:
            models = models or (f"omp at {source['path']}, which runs only a <provider>/<model-id> that the user "
                                "names. No listed model is named here")
        if source["error"] and not models:
            out.append(f"- {source['route']}: {source['error']}")
        else:
            out.append(f"- {source['route']} ({state}): {models or 'no models'}"
                       + (f". {source['error']}" if source["error"] else ""))
        out += [f"  - {note}" for note in source["notes"]]
    if full["orca"] is not None:
        agents = ", ".join(a["id"] + (" (default)" if a["default"] else "") for a in full["orca"]["agents"])
        out.append(f"- orca agents: {full['orca']['error'] or agents or 'none'}")
    for cli in full["other_clis"]:
        out.append(f"- {cli['name']} at {cli['path']}: no route. No role value names a model for it, so its models are not read")
    out.append(f"- vendors that run here: {', '.join(full['vendors_here']) or 'none'}")
    out.append("\n## Roles")
    for role, role_seats in full["roles"].items():
        for number, seat in enumerate(role_seats, 1):
            label = f"{role}, seat {number}" if role in PANELS else role
            text = f"{label}: {alternative(seat['runs'])} {where(seat['runs'])}."
            fallbacks = [f"{alternative(line)} {where(line)}" if line["route"] else f"{alternative(line)}, no route here ({line['reason']})"
                         for line in seat["fallbacks"]]
            out.append(text + (f" Fallback: {'; '.join(fallbacks)}." if fallbacks else ""))
    out.append("\n## Same-vendor check")
    if full["parent"] is None:
        out.append("- no --parent given, so an inherit-parent builder has no vendor and is never flagged")
    if not full["flags"]:
        out.append("- every builder role has a seat on another vendor in each review line")
    groups: dict = {}
    for flag in full["flags"]:
        groups.setdefault((flag["line"], flag["vendor"]), []).append(flag)
    for (line, own), flags in groups.items():
        first = flags[0]
        text = (f"- `{line}`: no seat runs on another vendor than {', '.join(f['builder'] for f in flags)} "
                f"({own or 'unknown vendor'}). Seats on that vendor: {', '.join(map(str, first['same'])) or 'none'}.")
        if first["offer"]:
            text += f" Offer: seat {first['offer']['seat']} becomes `{first['offer']['value']}`."
            if first["offer"]["quota"]:
                text += f" {quota_text(first['offer']['quota'])}."
        elif first["note"]:
            text += f" {first['note']}"
        out.append(text)
    out.append("\n## Review and second-vendor seats")
    if full["parent"] is None:
        out.append("- no --parent given, so no seat is marked as a second vendor")
    elif not any(seat["second_vendor"] for seat in full["seats"]):
        out.append(f"- no seat runs on a second vendor: every seat that runs here is on {home_vendor(full['parent'])} or inherit-parent")
    for seat in full["seats"]:
        label = f"{seat['role']}, seat {seat['seat']}" if seat["seat"] else seat["role"]
        if seat["model"] == "inherit-parent":
            out.append(f"- {label}: inherit-parent, no vendor.")
            continue
        text = f"- {label}: {seat['model']} {seat['effort']}, {seat['vendor']}, {where(seat)}"
        text += ", second vendor" if seat["second_vendor"] else ""
        if seat["quota"]:
            text += f". {quota_text(seat['quota'])}"
        if seat["route"] == ORCA_AGY:
            text += ". Whether a start through Orca's antigravity agent spends this quota is unobserved"
        out.append(text + ".")
    return "\n".join(out) + "\n"


def listed(text: str) -> list:
    return [item.strip() for item in text.split(",") if item.strip()]


def main(argv: Optional[list] = None) -> int:
    parser = argparse.ArgumentParser(description="List the agent CLIs and models setup-hstack can use, without a prompt.")
    parser.add_argument("--agent-tool", default="", help="comma-separated model values the host's agent tool lists")
    parser.add_argument("--efforts", default="", help="comma-separated efforts the agent tool lists; empty means any")
    parser.add_argument("--parent", help="the parent chat's model ID")
    parser.add_argument("--roles", help="a models file to show; - reads stdin")
    parser.add_argument("--host", choices=sorted(HOST_ROUTES), help="the host setup runs in, when its rules differ")
    parser.add_argument("--omp-search", help="also list omp's models whose id holds this text")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args(argv)
    if args.roles == "-":
        roles = sys.stdin.read()
    elif args.roles:
        roles = Path(args.roles).read_text(encoding="utf-8")
    elif Path(".hstack/models.md").is_file():
        roles = Path(".hstack/models.md").read_text(encoding="utf-8")
    else:
        roles = default_roles()
    named = frozenset(model for seats in parse_roles(roles).values() for seat in seats for model, _ in seat if "/" in model)
    found = detect(listed(args.agent_tool), listed(args.efforts) or None, host=args.host,
                   omp_named=named, omp_search=args.omp_search)
    full = report(found, roles, args.parent)
    sys.stdout.write(json.dumps(full, indent=2) + "\n" if args.json else render(full))
    return 0


if __name__ == "__main__":
    sys.exit(main())
