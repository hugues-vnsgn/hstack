import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import sys
from urllib.parse import unquote, urlsplit

arguments = [a for a in sys.argv[1:] if a != '--historical-release-0.1.0']
historical = '--historical-release-0.1.0' in sys.argv[1:]
supplied_root = Path(arguments[0] if arguments else Path(__file__).resolve().parents[1]).absolute()
if supplied_root.is_symlink() or not supplied_root.is_dir():
    print('repository-root: expected existing directory, not symlink', file=sys.stderr)
    sys.exit(1)
root = supplied_root.resolve()
errors = []
def fail(message):
    errors.append(message)
def inside(path, boundary):
    return path.resolve().is_relative_to(boundary.resolve())
def local(base, value, label):
    if not isinstance(value, str) or not value.startswith('./'):
        fail(f'{label}: expected ./ relative path')
        return None
    parts = PurePosixPath(value).parts
    if '\\' in value or '..' in parts or '$' in value or '%' in value:
        fail(f'{label}: unsafe relative path')
        return None
    target = base / value
    if not inside(target, base):
        fail(f'{label}: path escapes root')
        return None
    if not target.exists():
        fail(f'{label}: missing path {value}')
        return None
    return target

def no_duplicate_keys(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f'duplicate JSON key {key}')
        result[key] = value
    return result

def load(path):
    try:
        value = json.loads(path.read_text(), object_pairs_hook=no_duplicate_keys)
        if not isinstance(value, dict):
            raise ValueError('expected JSON object')
        return value
    except (OSError, ValueError) as exc:
        fail(f'{path.relative_to(root)}: {exc}')
        return {}

# Reject links even inside ignored planning snapshots, before following any files.
for directory, dirs, files in os.walk(root, followlinks=False):
    dirs[:] = [name for name in dirs if name not in {'.git', '__pycache__'}]
    if '.git' in files and Path(directory) != root:
        fail(f'{Path(directory).relative_to(root)}: a git worktree inside the repository. Every check walks the '
             'whole root, so remove it and make worktrees beside the repository with scripts/worktree.sh')
        dirs[:] = []
        continue
    for name in dirs + files:
        path = Path(directory) / name
        if path.is_symlink():
            fail(f'{path.relative_to(root)}: symlinks are forbidden')
if errors:
    print('\n'.join(errors), file=sys.stderr)
    sys.exit(1)

market = load(root / '.claude-plugin/marketplace.json')
standard = load(root / 'plugin/.claude-plugin/plugin.json')
# The Cursor manifests ship with hStack 0.5.7. The frozen 0.1.0 archive predates
# them, and a historical validation never loads a file the release did not have.
cursor_market = load(root / '.cursor-plugin/marketplace.json') if not historical else {}
cursor_plugin = load(root / 'plugin/.cursor-plugin/plugin.json') if not historical else {}
slug = re.compile(r'[a-z0-9]+(?:-[a-z0-9]+)*\Z')
manifests = [('marketplace', market), ('plugin', standard)]
if not historical:
    manifests += [('cursor marketplace', cursor_market), ('cursor plugin', cursor_plugin)]
for label, data in manifests:
    if not isinstance(data.get('name'), str) or not slug.fullmatch(data['name']):
        fail(f'{label}: invalid name')
    person = data.get('owner' if label.endswith('marketplace') else 'author')
    if not isinstance(person, dict) or not isinstance(person.get('name'), str) or not person['name'].strip():
        fail(f'{label}: missing owner/author name')
# Claude's marketplace carries a top-level description. Cursor's own loader reads
# the marketplace description from `metadata.description` instead, and its plugin
# entry carries the description the marketplace shows for the plugin.
if not isinstance(market.get('description'), str) or not market['description'].strip():
    fail('marketplace: missing description')
if not historical:
    cursor_metadata = cursor_market.get('metadata')
    if (not isinstance(cursor_metadata, dict)
            or not isinstance(cursor_metadata.get('description'), str)
            or not cursor_metadata['description'].strip()):
        fail('cursor marketplace: missing metadata description')
# Every version string a manifest carries must be a version, and the plugin
# manifests and the marketplace entries must agree on it. A version that
# drifts between the two marketplaces is the P3 bump bug waiting to happen.
VERSION = re.compile(r'\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?\Z')
if not VERSION.fullmatch(str(standard.get('version', ''))):
    fail('plugin: invalid version')
if standard.get('license') != 'MIT':
    fail('plugin: expected MIT license')
if not isinstance(standard.get('description'), str) or not standard['description'].strip():
    fail('plugin: missing description')
# The marketplace metadata version and each marketplace entry's version must be
# a version, and every one of them must be the plugin's version.
for label, data in manifests:
    metadata = data.get('metadata')
    if isinstance(metadata, dict) and 'version' in metadata:
        if not VERSION.fullmatch(str(metadata['version'])):
            fail(f'{label}: invalid metadata version')
        elif metadata['version'] != standard.get('version'):
            fail(f'{label}: metadata version differs from the plugin manifest')
    for position, entry in enumerate(data.get('plugins') or []):
        if not isinstance(entry, dict) or 'version' not in entry:
            continue
        if not VERSION.fullmatch(str(entry['version'])):
            fail(f'{label} entry {position}: invalid version')
        elif entry['version'] != standard.get('version'):
            fail(f'{label} entry {position}: version differs from the plugin manifest')
allowed = {'name', 'version', 'description', 'author', 'license', 'keywords', 'skills', 'agents', 'homepage', 'repository'}
if set(standard) - allowed:
    fail('plugin: unsupported WP1 fields ' + ', '.join(sorted(set(standard) - allowed)))
plugins = market.get('plugins')
entry = None
if not isinstance(plugins, list) or len(plugins) != 1 or not isinstance(plugins[0], dict):
    fail('marketplace: expected one plugin entry')
else:
    entry = plugins[0]
    if entry.get('name') != standard.get('name'):
        fail('marketplace: plugin name mismatch')
    if entry.get('source') != './plugin':
        fail('marketplace: expected source ./plugin')
    local(root, entry.get('source'), 'marketplace source')

# The Cursor manifests describe the same plugin for Cursor's own loader, so every
# field that names the plugin must match the Claude manifest. Cursor resolves
# `source` relative to the marketplace root, and its loader reads a plugin
# manifest from `.cursor-plugin/plugin.json`.
cursor_entry = {}
if not historical:
    if not re.fullmatch(r'\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?', str(cursor_plugin.get('version', ''))):
        fail('cursor plugin: invalid version')
    if cursor_plugin.get('license') != 'MIT':
        fail('cursor plugin: expected MIT license')
    if set(cursor_plugin) - allowed:
        fail('cursor plugin: unsupported fields ' + ', '.join(sorted(set(cursor_plugin) - allowed)))
    cursor_plugins = cursor_market.get('plugins')
    if not isinstance(cursor_plugins, list) or len(cursor_plugins) != 1 or not isinstance(cursor_plugins[0], dict):
        fail('cursor marketplace: expected one plugin entry')
    else:
        cursor_entry = cursor_plugins[0]
        source = cursor_entry.get('source')
        if not isinstance(source, str) or not source:
            fail('cursor marketplace: expected a source path')
        elif source.startswith('/') or '..' in PurePosixPath(source).parts:
            fail('cursor marketplace: expected a relative source')
        else:
            # Cursor resolves `source` relative to the marketplace root, so a
            # bare directory name and a ./ one name the same tree.
            if not local(root, './' + source, 'cursor marketplace source'):
                fail('cursor marketplace: source does not resolve inside the repository')
    if cursor_market.get('owner') != market.get('owner'):
        fail('cursor marketplace: owner differs from the Claude marketplace')

    # One plugin identity across all four manifests. A user installs hStack from
    # either marketplace, so a field that names the plugin must not differ by host.
    IDENTITY = ('name', 'version', 'description', 'author', 'license')
    for field in IDENTITY:
        if cursor_plugin.get(field) != standard.get(field):
            fail(f'cursor plugin: {field} differs from the Claude manifest')
    for label, entry in (('marketplace', entry), ('cursor marketplace', cursor_entry)):
        if not isinstance(entry, dict):
            continue
        for field in IDENTITY:
            if entry.get(field) != standard.get(field):
                fail(f'{label}: plugin {field} differs from the plugin manifest')
    # The keywords are how a user finds the plugin in each host's marketplace,
    # so the two plugin manifests must offer the same ones.
    if cursor_plugin.get('keywords') != standard.get('keywords'):
        fail('cursor plugin: keywords differ from the Claude manifest')
    for label, entry in (('marketplace', entry), ('cursor marketplace', cursor_entry)):
        if not isinstance(entry, dict):
            continue
        if 'keywords' in entry and entry['keywords'] != standard.get('keywords'):
            fail(f'{label}: plugin keywords differ from the plugin manifest')
    # Cursor resolves a skill or agent path relative to the plugin root and reads a
    # skills path as a directory of skill folders.
    for field in ('skills', 'agents'):
        value = cursor_plugin.get(field)
        if not isinstance(value, str) or not value.startswith('./'):
            fail(f'cursor plugin: expected a ./ relative {field} path')
            continue
        target = local(root / 'plugin', value, f'cursor plugin {field}')
        if target and not target.is_dir():
            fail(f'cursor plugin {field}: expected directory')

# Google Antigravity reads its own manifest from `.antigravity-plugin/plugin.json`,
# hooks only from the plugin's root `hooks.json`, and agents from `agents/` plus the
# folders a root `agents.json` names, where a named folder wins over `agents/` for an
# agent of the same name. `agy plugin validate` 1.5.27 reported exactly that.
AGY_HOOK_COMMAND = 'sh ./hooks/host-detect.sh antigravity'
AGY_AGENT_TOOLS = '[read_file, edit_file, write_file, run_command, manage_task, search_web]'
if not historical:
    agy_plugin = load(root / 'plugin/.antigravity-plugin/plugin.json')
    # Antigravity's schema takes the author as a string or an object; the object
    # keeps the one identity check the other manifests use.
    for field in ('name', 'version', 'description', 'author', 'license', 'keywords'):
        if agy_plugin.get(field) != standard.get(field):
            fail(f'antigravity plugin: {field} differs from the Claude manifest')
    # `skills/` is the default folder, and Antigravity has no agents field.
    # `$schema` would switch its loader to the portable Agent Plugins layout.
    # Only the Antigravity Marketplace shows a display name, a logo and prompts.
    AGY_FIELDS = (allowed - {'skills', 'agents'}) | {'displayName', 'logo', 'suggestedPrompts'}
    if set(agy_plugin) - AGY_FIELDS:
        fail('antigravity plugin: unsupported fields ' + ', '.join(sorted(set(agy_plugin) - AGY_FIELDS)))
    # The Marketplace listing rules in https://antigravity.google/docs/build-plugins.md.
    title = agy_plugin.get('displayName')
    title = title.strip() if isinstance(title, str) else ''
    if not title or re.match(r'(antigravity|gemini|claude|cursor)', title, re.I) \
            or re.search(r'(plugin|mcp)\Z', title, re.I):
        fail('antigravity plugin: expected a displayName with no Antigravity, Gemini, Claude or Cursor prefix '
             'and no Plugin or MCP suffix')
    logo = agy_plugin.get('logo')
    image = local(root / 'plugin', './' + logo, 'antigravity plugin logo') \
        if isinstance(logo, str) and not logo.startswith('/') else None
    if not image or not image.is_file() or image.suffix not in {'.svg', '.png', '.jpg', '.jpeg', '.webp'}:
        fail('antigravity plugin: expected logo to name an .svg, .png, .jpg, .jpeg or .webp file inside plugin/')
    prompts = agy_plugin.get('suggestedPrompts')
    if not isinstance(prompts, list) or not 1 <= len(prompts) <= 3 \
            or not all(isinstance(prompt, str) and prompt.strip() for prompt in prompts):
        fail('antigravity plugin: expected 1 to 3 suggestedPrompts, each with text')
    if not (root / 'plugin/README.md').is_file():
        fail('antigravity plugin: missing plugin/README.md, which the Marketplace shows before install')
    for shadow in ('plugin/plugin.json', 'plugin/.gemini-plugin/plugin.json'):
        if (root / shadow).exists():
            fail(f'antigravity plugin: {shadow} competes with .antigravity-plugin/plugin.json')

    agy_hooks = load(root / 'plugin/hooks.json')
    group = agy_hooks.get('hstack') if set(agy_hooks) == {'hstack'} else None
    starts = group.get('SessionStart') if isinstance(group, dict) and set(group) == {'SessionStart'} else None
    if not isinstance(starts, list) or len(starts) != 1 or not isinstance(starts[0], dict):
        fail('antigravity hooks: expected one hstack SessionStart command')
    else:
        hook = starts[0]
        if hook.get('type') != 'command' or hook.get('command') != AGY_HOOK_COMMAND:
            fail(f'antigravity hooks: expected the command {AGY_HOOK_COMMAND}')
        if not isinstance(hook.get('timeout'), int) or hook['timeout'] < 1:
            fail('antigravity hooks: expected a timeout')

    agy_agents = load(root / 'plugin/agents.json')
    entries = agy_agents.get('entries')
    if set(agy_agents) != {'entries'} or not isinstance(entries, list) or len(entries) != 1 \
            or not isinstance(entries[0], dict) or set(entries[0]) != {'path'}:
        fail('antigravity agents: expected one entries path')
    else:
        folder = local(root / 'plugin', './' + str(entries[0]['path']), 'antigravity agents')
        claude_agents = {p.name: p for p in (root / 'plugin/agents').glob('*.md')}
        agy_files = {p.name: p for p in folder.glob('*.md')} if folder and folder.is_dir() else {}
        if folder and set(agy_files) != set(claude_agents):
            fail('antigravity agents: expected one Antigravity file per agent in agents/')
        frontmatter = re.compile(r'\A---\n(.*?)\n---\n', re.S)
        for name in sorted(set(agy_files) & set(claude_agents)):
            agy_text, claude_text = agy_files[name].read_text(), claude_agents[name].read_text()
            agy_head, claude_head = frontmatter.match(agy_text), frontmatter.match(claude_text)
            if not agy_head or not claude_head:
                fail(f'antigravity agents: {name} has no frontmatter')
                continue
            # The body is the agent's prompt, so the two hosts must run the same one.
            if agy_text[agy_head.end():] != claude_text[claude_head.end():]:
                fail(f'antigravity agents: {name} body differs from agents/{name}')
            agy_fields = dict(line.split(': ', 1) for line in agy_head[1].splitlines())
            claude_fields = dict(line.split(': ', 1) for line in claude_head[1].splitlines())
            for field in ('name', 'description'):
                if agy_fields.get(field) != claude_fields.get(field):
                    fail(f'antigravity agents: {name} {field} differs from agents/{name}')
            # An Antigravity agent with no tools list gets a small read-only set, so
            # a code delegate needs the list. Claude Code would read the same field
            # as its own allowlist, which is why the two files are separate.
            if agy_fields.get('tools') != AGY_AGENT_TOOLS:
                fail(f'antigravity agents: {name} expected tools {AGY_AGENT_TOOLS}')
            if 'tools' in claude_fields:
                fail(f'agents: {name} sets tools, which Claude Code reads as an allowlist')

skill_dirs = standard.get('skills')
if isinstance(skill_dirs, str):
    skill_dirs = [skill_dirs]
if not isinstance(skill_dirs, list) or not skill_dirs:
    fail('plugin: expected skill paths')
    skill_dirs = []
found = set()
for value in skill_dirs:
    target = local(root / 'plugin', value, 'skills')
    if target:
        if not target.is_dir():
            fail('skills: expected directory')
        else:
            found.update(target.rglob('SKILL.md'))
if not found:
    fail('plugin: no skills found')
# Every skill shipped under the default location must also be validated.
found.update((root / 'plugin/skills').rglob('SKILL.md'))
for value in standard.get('agents', []) if isinstance(standard.get('agents', []), list) else [standard['agents']]:
    target = local(root / 'plugin', value, 'agents')
    if target and (not target.is_file() or target.suffix != '.md'):
        fail('agents: expected Markdown file')

names, descriptions = set(), set()
for path in sorted(found):
    text = path.read_text(encoding='utf-8')
    match = re.match(r'\A---\r?\n(.*?)\r?\n---(?:\r?\n|\Z)', text, re.S)
    if not match:
        fail(f'{path.relative_to(root)}: missing frontmatter')
        continue
    fields = {}
    for line in match[1].splitlines():
        if not line.strip() or line.lstrip().startswith('#'):
            continue
        pair = re.fullmatch(r'([a-z][a-z-]*):\s+(.+)', line)
        if not pair:
            fail(f'{path.relative_to(root)}: unsupported frontmatter line; WP1 accepts single-line "key: value" scalars')
            continue
        if pair[1] in fields:
            fail(f'{path.relative_to(root)}: invalid or duplicate frontmatter field')
            continue
        key, value = pair.groups()
        if key == 'paths':
            try:
                value = json.loads(value)
                if not isinstance(value, list) or not value or not all(isinstance(p, str) and p for p in value):
                    raise ValueError('expected nonempty glob list')
            except ValueError:
                fail(f'{path.relative_to(root)}: invalid paths glob list')
                continue
        elif value.startswith('"'):
            try:
                value = json.loads(value)
            except ValueError:
                fail(f'{path.relative_to(root)}: invalid quoted scalar')
                continue
        elif value.startswith("'"):
            # YAML single quotes escape an apostrophe by doubling it.
            if not re.fullmatch(r"'(?:[^']|'')*'", value):
                fail(f'{path.relative_to(root)}: invalid quoted scalar')
                continue
            value = value[1:-1].replace("''", "'")
        elif value[0] in '|>[{&*!' or ': ' in value or ' #' in value:
            fail(f'{path.relative_to(root)}: unsupported scalar; use quotes')
            continue
        if pair[2] == value:
            if value in {'true', 'false'}:
                value = value == 'true'
            elif value in {'null', '~'}:
                value = None
            elif re.fullmatch(r'[+-]?\d+(?:\.\d+)?', value):
                value = float(value)
        fields[key] = value
    name, description = fields.get('name'), fields.get('description')
    if not isinstance(name, str) or not slug.fullmatch(name) or len(name) > 64 or name != path.parent.name:
        fail(f'{path.relative_to(root)}: name must match skill folder')
    if name in names:
        fail(f'{path.relative_to(root)}: duplicate skill name')
    names.add(name)
    if not isinstance(description, str) or not description.strip() or len(description) > 1024 or description in {'null', 'true', 'false', '~'}:
        fail(f'{path.relative_to(root)}: missing or invalid description')
    elif description.strip().casefold() in descriptions:
        fail(f'{path.relative_to(root)}: duplicate skill description')
    else:
        descriptions.add(description.strip().casefold())
    if 'disable-model-invocation' in fields and not isinstance(fields['disable-model-invocation'], bool):
        fail(f'{path.relative_to(root)}: expected boolean disable-model-invocation')

# Preserve one verbatim upstream reference to a deliberately deferred helper.
# This receipt is bounded to known bytes and cannot allow arbitrary broken links.
deferred_links, deferred_warnings = set(), []
receipt_path = root / 'docs/upstream/wp2-provenance.json'
if receipt_path.exists():
    receipt = load(receipt_path)
    deferred = receipt.get('deferred_links', [])
    expected_source = 'plugin/skills/principle-explain-the-number/SKILL.md'
    expected_target = '../benchmark-checklist/SKILL.md'
    expected_sha256 = '5aac99e7ce0bb1b37e2579acf4fe88c32a1456d9d46afd4a57cfe1df9092e89c'
    expected_pin = 'e43c7ee26e0038c6c1fa8380dd34ce86ff94cb2a'
    if deferred == [] and (root / 'plugin/skills/benchmark-checklist/SKILL.md').is_file():
        pass  # The approved restoration ships the dependency; no exception remains.
    elif not isinstance(deferred, list) or len(deferred) != 1:
        fail('WP2 deferred link: expected exactly one bounded receipt')
    else:
        row = deferred[0]
        if (not isinstance(row, dict) or
                set(row) != {'source', 'target', 'source_sha256', 'reason'} or
                row.get('source') != expected_source or
                row.get('target') != expected_target or
                row.get('source_sha256') != expected_sha256 or
                not isinstance(row.get('reason'), str) or not row['reason'].strip()):
            fail('WP2 deferred link: invalid source, target, hash or reason')
        elif (receipt.get('repository') != 'https://github.com/cursor/plugins' or
                receipt.get('revision') != expected_pin or
                receipt.get('upstream_version') != '0.15.9'):
            fail('WP2 deferred link: upstream pin mismatch')
        else:
            files = receipt.get('files')
            matches = [item for item in files if isinstance(item, dict) and
                       item.get('destination') == expected_source] if isinstance(files, list) else []
            source = root / expected_source
            if (len(matches) != 1 or matches[0].get('source') !=
                    'pstack/skills/principle-explain-the-number/SKILL.md' or
                    matches[0].get('disposition') != 'verbatim' or
                    matches[0].get('sha256') != expected_sha256):
                fail('WP2 deferred link: missing matching verbatim provenance')
            elif not source.is_file() or hashlib.sha256(source.read_bytes()).hexdigest() != expected_sha256:
                fail('WP2 deferred link: source bytes differ from pinned upstream')
            elif (source.parent / expected_target).exists():
                fail('WP2 deferred link: target is present; remove stale deferral')
            else:
                deferred_links.add((expected_source, expected_target))

# A source snapshot is not authored host metadata. Validate its actual immutable
# bytes and effective loaders before exempting upstream formatting from the
# authored-document parser. No filename-only vendor exemption is allowed.
core_validated = False
if historical and standard.get('version') != '0.1.0':
    fail('historical validation only accepts release 0.1.0')
if not historical:
    try:
        from check_core import check
        check(root)
        core_validated = True
    except (ValueError, OSError, KeyError, TypeError) as exc:
        fail('core parity: ' + str(exc))
    if not core_validated:
        print('\n'.join(errors), file=sys.stderr)
        sys.exit(1)

# This small link checker covers authored inline and full/collapsed references.
def prose(text):
    text = re.sub(r'^(`{3,}|~{3,}).*?^\1[^\n]*$', '', text, flags=re.M | re.S)
    return re.sub(r'`[^`\n]*`', '', text)
def headings(path):
    counts, anchors = {}, set()
    for title in re.findall(r'^#{1,6}\s+(.+?)\s*#*\s*$', re.sub(r'^(`{3,}|~{3,}).*?^\1[^\n]*$', '', path.read_text(), flags=re.M | re.S), re.M):
        base = re.sub(r'[^\w\- ]', '', title.lower()).replace(' ', '-')
        count = counts.get(base, 0)
        anchors.add(base if count == 0 else f'{base}-{count}')
        counts[base] = count + 1
    return anchors
for path in sorted(root.rglob('*.md')):
    relative = path.relative_to(root)
    if '.git' in relative.parts or relative.parts[:2] == ('docs', 'planning'):
        continue
    if core_validated and relative.parts[:2] == ('plugin', 'core'):
        continue
    text = prose(path.read_text(encoding='utf-8'))
    definitions = dict(re.findall(r'^\s*\[([^\]]+)\]:\s*(\S+)', text, re.M))
    definitions = {key.casefold(): value for key, value in definitions.items()}
    links = re.findall(r'!?\[[^\]\n]*\]\((<[^>]+>|[^\s)]+)(?:\s+"[^"]*")?\)', text)
    links += list(definitions.values())
    for label, reference in re.findall(r'!?\[([^\]\n]+)\]\[([^\]\n]*)\]', text):
        reference = (reference or label).casefold()
        if reference not in definitions:
            fail(f'{relative}: undefined link reference {reference}')
        else:
            links.append(definitions[reference])
    for value in links:
        value = value.removeprefix('<').removesuffix('>')
        parsed = urlsplit(value)
        if parsed.scheme or parsed.netloc:
            if parsed.scheme not in {'https', 'http', 'mailto'} or (not parsed.scheme and parsed.netloc):
                fail(f'{relative}: unsupported link {value}')
            continue
        decoded = unquote(parsed.path)
        if decoded.startswith('/') or '\\' in decoded:
            fail(f'{relative}: absolute local link {value}')
            continue
        target = path.parent / decoded if decoded else path
        if not inside(target, root):
            fail(f'{relative}: link escapes root {value}')
        elif not target.exists():
            if (str(relative), value) in deferred_links:
                deferred_warnings.append(f'DEFERRED: {relative} -> {value} (pstack 0.15.9 helper deferred to 0.2; source bytes verified)')
            else:
                fail(f'{relative}: broken local link {value}')
        elif parsed.fragment and target.suffix == '.md' and unquote(parsed.fragment) not in headings(target):
            fail(f'{relative}: missing heading {value}')
# The product is hStack. The upstream project's name belongs only where it names upstream
# itself: the upstream records, dated history, the legacy path map with its readers, verbatim
# upstream fixtures, and this repository's own scripts and tests. `upstack` is another word.
UPSTREAM_NAME = re.compile(rb'(?<![A-Za-z])pstack', re.I)
UPSTREAM_NAME_FOLDERS = ('docs/upstream/', 'provenance/', 'docs/adr/', 'docs/journals/',
                         'docs/planning/', 'plans/', 'scripts/', 'tests/')
UPSTREAM_NAME_FILES = {'plugin/adapters/runtime/payload.json', 'plugin/adapters/runtime/payload.py'}
def may_name_upstream(name):
    return (name.startswith(UPSTREAM_NAME_FOLDERS) or name in UPSTREAM_NAME_FILES
            or re.fullmatch(r'docs/RELEASE-[^/]+\.md', name) is not None
            or (name.startswith('plugin/skills/statechart/scripts/test/corpus/') and name.endswith('.out')))
if not historical:
    surfaces = {path for pattern in ('*.md', '*.html') for path in root.rglob(pattern)}
    surfaces |= {path for path in (root / 'plugin').rglob('*')}
    for path in sorted(surfaces):
        relative = path.relative_to(root)
        if (not path.is_file() or path.is_symlink() or may_name_upstream(relative.as_posix())
                or {'.git', '__pycache__', 'node_modules'} & set(relative.parts)):
            continue
        for number, line in enumerate(path.read_bytes().splitlines(), 1):
            if UPSTREAM_NAME.search(line):
                fail(f'{relative.as_posix()}:{number}: names the upstream project; '
                     'write hStack, or "upstream" where the other project is meant')
if errors:
    print('\n'.join(errors), file=sys.stderr)
    sys.exit(1)
for warning in sorted(set(deferred_warnings)):
    print(warning)
print(f'PASS: manifests, {len(found)} skill(s), paths and authored Markdown links')
