import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
SKILL = ROOT / 'plugin/skills/setup-hstack'
SPEC = importlib.util.spec_from_file_location('hstack_setup_detect', SKILL / 'scripts/detect.py')
detect = importlib.util.module_from_spec(SPEC)
WRITES, sys.dont_write_bytecode = sys.dont_write_bytecode, True
SPEC.loader.exec_module(detect)
sys.dont_write_bytecode = WRITES

FIXTURES = ROOT / 'tests/fixtures'
AGY_MODELS = (FIXTURES / 'agy/agy-1.5.25.txt').read_text().split('$ agy models\n', 1)[1].split('$ ', 1)[0]
AGY_HYDROGEN_ONLY = (FIXTURES / 'agy/agy-1.5.29-models.txt').read_text()
DEFAULTS = (SKILL / 'SKILL.md').read_text().split('### 5.', 1)[1].split('```', 2)[1]
CLAUDE_TOOL = ['opus', 'sonnet', 'haiku', 'fable']
EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max']

STUB = '''import json, os, sys
from pathlib import Path
name = Path(sys.argv[0]).name
with open(os.environ['STUB_LOG'], 'a') as log:
    log.write(json.dumps([name, *sys.argv[1:]]) + '\\n')
words = [arg for arg in sys.argv[1:] if not arg.startswith('-') and arg != 'json']
key = '_'.join([name, *words]).replace('-', '_').upper()
path = os.environ.get('STUB_' + key)
if not path:
    sys.exit(1)
sys.stdout.write(Path(path).read_text())
'''

ECHO_TOKEN = '''import json, os, sys
from pathlib import Path
token = os.environ['ORCA_BOT_TOOLS_TOKEN']
sys.stderr.write(token + '\\n')
args = sys.argv[1:]
if Path(sys.argv[0]).name == 'agy':
    sys.stdout.write('gemini-4-hydrogen-high\\t' + token + '\\n' if args == ['models'] else token)
elif args[:2] == ['agent', 'installed']:
    sys.stdout.write(Path(os.environ['STUB_INSTALLED']).read_text())
elif 'antigravity' in args:
    efforts = [{'value': 'high', 'label': token}]
    print(json.dumps({'ok': True, 'result': {'models': [{'id': 'gemini-4-hydrogen', 'label': token, 'efforts': efforts}]}}))
else:
    print(json.dumps({'ok': False, 'error': {'code': 'model_list_failed', 'message': token}}))
'''


class Stubs(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix='hstack-detect-')
        self.addCleanup(temp.cleanup)
        self.area = Path(temp.name).resolve()
        self.bin = self.area / 'bin'
        self.bin.mkdir()
        self.log = self.area / 'calls.jsonl'
        self.env = {'PATH': str(self.bin), 'STUB_LOG': str(self.log)}

    def stub(self, name, **outputs):
        path = self.bin / name
        path.write_text(f'#!{sys.executable}\n' + STUB)
        path.chmod(0o755)
        for key, text in outputs.items():
            file = self.area / f'{name}-{key}.out'
            file.write_text(text if isinstance(text, str) else json.dumps(text))
            self.env[f'STUB_{name.upper()}_{key.upper()}'] = str(file)

    def agy(self, models=AGY_MODELS, usage=None):
        outputs = {'models': models}
        if usage is not None:
            outputs['usage'] = usage
        self.stub('agy', **outputs)

    def orca(self, agents=('claude', 'codex', 'gemini', 'antigravity'), claude=None, antigravity=None):
        installed = json.loads((FIXTURES / 'orca/orca-1.4.306-agent-installed.json').read_text())
        installed['result']['agents'] = [a for a in installed['result']['agents'] if a['id'] in agents]
        outputs = {'agent_installed': installed,
                   'agent_models_claude': claude or (FIXTURES / 'orca/orca-1.4.306-models-claude.json').read_text(),
                   'agent_models_antigravity': antigravity
                   or (FIXTURES / 'orca/orca-1.4.306-models-antigravity.json').read_text()}
        self.stub('orca', **outputs)

    def calls(self):
        return [json.loads(line) for line in self.log.read_text().splitlines()] if self.log.exists() else []

    def found(self, where='plain', models=CLAUDE_TOOL, efforts=EFFORTS, **env):
        context = {'plain': {}, 'pane': {'ORCA_PANE_KEY': 'p'}, 'bot': {'ORCA_BOT_TOOLS_TOKEN': 'secret'}}[where]
        with patch.dict(os.environ, self.env):
            return detect.detect(models, efforts, {**context, **env})

    def report(self, roles, where='plain', parent='claude-opus-5-5', **found):
        found = self.found(where, **found)
        with patch.dict(os.environ, self.env):
            return detect.report(found, roles, parent)

    def source(self, found, route):
        return next(source for source in found['sources'] if source['route'] == route)


class StepOneDetection(Stubs):
    def test_each_source_lists_its_models_and_no_command_sends_a_prompt(self):
        self.agy()
        self.orca()
        self.stub('codex')
        found = self.found('pane')
        self.assertEqual(self.source(found, 'the agent tool')['models']['claude-opus-5-5'], EFFORTS)
        self.assertEqual(self.source(found, 'agy')['models'],
                         {'gemini-4-neon': ['low', 'medium', 'high', 'xhigh'],
                          'gemini-4-carbon': ['low', 'medium', 'high'],
                          'gemini-4-hydrogen': ['low', 'medium', 'high', 'xhigh']})
        self.assertEqual([a['id'] for a in found['orca']['agents']], ['claude', 'codex', 'gemini', 'antigravity'])
        self.assertEqual(found['other_clis'], [{'name': 'codex', 'path': str(self.bin / 'codex')}])
        self.assertEqual(self.calls(), [['agy', 'models'], ['orca', 'agent', 'installed', '--json'],
                                        ['orca', 'agent', 'models', '--agent', 'claude', '--json'],
                                        ['orca', 'agent', 'models', '--agent', 'antigravity', '--json']])

    def test_orca_is_asked_only_when_a_pane_or_bot_variable_is_set_and_the_token_is_never_printed(self):
        self.orca()
        self.assertIsNone(self.found('plain')['orca'])
        self.assertEqual(self.calls(), [])
        for where in ('pane', 'bot'):
            with self.subTest(where=where):
                self.assertIsNotNone(self.found(where)['orca'])
        self.assertEqual(self.found('pane', ORCA_BOT_TOOLS_TOKEN='secret')['context'], 'pane')
        with patch.dict(os.environ, self.env):
            full = detect.report(self.found('bot'), '', None)
        self.assertNotIn('secret', json.dumps(full) + detect.render(full))

    def test_orca_counts_only_full_ids_with_efforts_under_the_agent_their_family_routes_to(self):
        self.orca()
        found = self.found('pane')
        self.assertEqual(sorted(self.source(found, 'orca --agent claude')['models']),
                         ['claude-fable-5-2', 'claude-haiku-5-5', 'claude-opus-5-5', 'claude-sonnet-5-5'])
        self.assertEqual(self.source(found, 'orca --agent antigravity')['models'],
                         {'gemini-4-neon': ['low', 'medium', 'high', 'xhigh'],
                          'gemini-4-carbon': ['low', 'medium', 'high'],
                          'gemini-4-hydrogen': ['low', 'medium', 'high', 'xhigh']})

    def test_a_missing_or_failing_cli_detects_nothing_and_says_why(self):
        self.stub('orca')
        found = self.found('pane')
        self.assertEqual(self.source(found, 'agy')['error'], 'agy is not on PATH')
        self.assertEqual(found['orca']['error'], 'orca agent installed --json exited 1')
        self.assertEqual([s['route'] for s in found['sources']], ['the agent tool', 'agy'])
        self.orca(antigravity={'ok': False, 'error': {'code': 'capability_unsupported'}})
        found = self.found('bot')
        self.assertEqual(self.source(found, 'orca --agent antigravity')['models'], {})
        self.assertIn('capability_unsupported', self.source(found, 'orca --agent antigravity')['error'])

    def test_an_alias_counts_for_its_id_unless_the_pin_or_the_provider_names_another_model(self):
        self.assertIn('claude-opus-5-5', self.source(self.found(), 'the agent tool')['models'])
        tool = self.source(self.found(ANTHROPIC_DEFAULT_OPUS_MODEL='claude-opus-5-5'), 'the agent tool')
        self.assertIn('claude-opus-5-5', tool['models'])
        tool = self.source(self.found(ANTHROPIC_DEFAULT_OPUS_MODEL='claude-opus-4-1'), 'the agent tool')
        self.assertNotIn('claude-opus-5-5', tool['models'])
        self.assertIn('claude-sonnet-5-5', tool['models'])
        self.assertIn('ANTHROPIC_DEFAULT_OPUS_MODEL names claude-opus-4-1', tool['notes'][0])
        tool = self.source(self.found(CLAUDE_CODE_USE_BEDROCK='1'), 'the agent tool')
        self.assertEqual(tool['models'], {})

    def test_each_step_runs_the_script_with_the_agent_tools_values_and_it_reads_no_model_list_from_other_clis(self):
        body = ' '.join((SKILL / 'SKILL.md').read_text().split())
        detected = body.split('### 1.', 1)[1].split('### 2.', 1)[0]
        for phrase in ('python3 <skill dir>/scripts/detect.py --agent-tool <models> --efforts <efforts> '
                       '--parent <model ID>', 'The script sends no prompt',
                       "It also checks `PATH` for a fixed list of five other agent CLIs, the script's `OTHER_CLIS`, "
                       'and lists each one it finds',
                       'the script reads no model list from them'):
            self.assertIn(phrase, detected)
        self.assertEqual(detect.OTHER_CLIS, ('codex', 'gemini', 'omp', 'cursor-agent', 'opencode'))
        for step, end, flag in (('### 3.', '### 4.', '--roles -'), ('### 6.', '### 7.', '--roles .hstack/models.md')):
            with self.subTest(step=step):
                self.assertIn(f"with step 1's `--agent-tool`, `--efforts` and `--parent` values and `{flag}`",
                              body.split(step, 1)[1].split(end, 1)[0])
        self.stub('codex', models='codex-model')
        self.assertEqual([cli['name'] for cli in self.found()['other_clis']], ['codex'])
        self.assertEqual(self.calls(), [])


class StepThreeDisplay(Stubs):
    def test_each_role_shows_the_alternative_that_runs_here_and_each_fallback_with_its_route_or_reason(self):
        self.agy(models=(FIXTURES / 'agy/agy-1.5.29-models.txt').read_text())
        roles = self.report('bug-fix: claude-opus-5-5 xhigh or gemini-4-neon xhigh\n'
                                     'swarm workers: gemini-4-hydrogen high or claude-opus-5-5 high\n'
                                     'perf-issue: gemini-4-carbon xhigh or gemini-4-neon xhigh\n')['roles']
        self.assertEqual(roles['bug-fix'][0]['runs']['route'], 'the agent tool')
        self.assertEqual(roles['bug-fix'][0]['fallbacks'][0]['reason'], 'not detected')
        self.assertEqual(roles['swarm workers'][0]['runs']['route'], 'agy')
        self.assertEqual(roles['perf-issue'][0]['runs'],
                         {'model': 'inherit-parent', 'effort': 'xhigh', 'route': 'the parent model', 'reason': ''})
        text = detect.render(self.report('swarm workers: gemini-4-hydrogen high or claude-opus-5-5 high\n'))
        self.assertIn('swarm workers: gemini-4-hydrogen high through agy. Fallback: claude-opus-5-5 high on the '
                      'agent tool.', text)

    def test_an_effort_a_source_does_not_offer_and_a_source_that_cannot_start_are_named(self):
        self.agy()
        self.orca()
        seat = self.report('arena runners: gemini-4-carbon xhigh or claude-opus-5-5 high\n',
                           'pane')['roles']['arena runners'][0]
        self.assertIn('not offered at xhigh: agy offers low, medium, high', seat['fallbacks'][0]['reason'])
        self.agy(models='')
        seat = self.report('interrogate reviewers: gemini-4-neon high or claude-opus-5-5 high\n',
                           'pane')['roles']['interrogate reviewers'][0]
        self.assertEqual(seat['runs']['route'], 'the agent tool')
        self.assertIn('only orca --agent antigravity lists it', seat['fallbacks'][0]['reason'])

    def test_a_bot_runs_only_orca_routes_and_an_alternative_only_agy_lists_has_none(self):
        self.agy()
        self.orca(agents=('claude',))
        roles = self.report('interrogate reviewers: gemini-4-neon high or claude-opus-5-5 high\n', 'bot')['roles']
        seat = roles['interrogate reviewers'][0]
        self.assertEqual(seat['runs']['route'], 'orca --agent claude')
        self.assertIn('only agy lists it', seat['fallbacks'][0]['reason'])
        self.orca()
        seat = self.report('interrogate reviewers: gemini-4-neon high or claude-opus-5-5 high\n',
                           'bot')['roles']['interrogate reviewers'][0]
        self.assertEqual(seat['runs']['route'], 'orca --agent antigravity')

    def test_in_a_bot_an_alternative_orca_lists_and_agy_models_does_not_has_no_route(self):
        self.agy(models=AGY_HYDROGEN_ONLY)
        self.orca()
        full = self.report(DEFAULTS, 'bot')
        lines = [line for seats in full['roles'].values() for seat in seats for line in seat['lines']]
        unlisted = [line for line in lines if line['model'] in ('gemini-4-neon', 'gemini-4-carbon')]
        self.assertTrue(unlisted)
        for line in unlisted:
            self.assertEqual((line['route'], line['reason']), (None, 'Orca lists it, `agy models` does not'))
        self.assertEqual({seat['runs']['model'] for seats in full['roles'].values() for seat in seats},
                         {'claude-opus-5-5', 'claude-fable-5-2'})
        self.assertEqual([(f['builder'], f['line']) for f in full['flags']],
                         [(b, line) for b in detect.BUILDERS for line in detect.REVIEWS])
        self.assertEqual({f['offer']['value'] for f in full['flags']}, {'gemini-4-hydrogen high or claude-opus-5-5 high'})
        text = detect.render(full)
        self.assertIn('  - gemini-4-neon at low, medium, high, xhigh: Orca lists it, `agy models` does not', text)
        self.assertIn('interrogate reviewers, seat 3: claude-opus-5-5 high through orca --agent claude. Fallback: '
                      'gemini-4-neon high, no route here (Orca lists it, `agy models` does not).', text)
        self.agy(models='')
        full = self.report(DEFAULTS, 'bot')
        self.assertEqual(full['vendors_here'], ['Anthropic'])
        self.assertTrue(all(f['offer'] is None and f['note'] == 'The check cannot run on another vendor here.'
                            for f in full['flags']))

    def test_in_a_bot_with_agy_models_unreadable_orcas_list_stands_and_the_line_says_unverified(self):
        self.orca()
        full = self.report('interrogate reviewers: gemini-4-neon high or claude-opus-5-5 high\n', 'bot')
        runs = full['roles']['interrogate reviewers'][0]['runs']
        self.assertEqual((runs['route'], runs['reason']), ('orca --agent antigravity', 'unverified: agy models unreadable'))
        text = detect.render(full)
        self.assertIn('interrogate reviewers, seat 1: gemini-4-neon high through orca --agent antigravity '
                      '(unverified: agy models unreadable).', text)
        self.assertIn("  - unverified: agy models unreadable, so Orca's list stands", text)

    def test_with_no_roles_file_the_script_shows_the_step_5_shape(self):
        shape = (SKILL / 'SKILL.md').read_text().split('### 5.', 1)[1].split('```', 2)[1]
        self.assertEqual(detect.default_roles(), shape)
        self.assertEqual(len(detect.parse_roles(shape)), 9)
        self.assertEqual(len(detect.parse_roles(shape)['interrogate reviewers']), 3)


class SameVendorCheck(Stubs):
    def flags(self, roles=DEFAULTS, **kwargs):
        return [(f['builder'], f['line']) for f in self.report(roles, **kwargs)['flags']]

    def test_the_shipped_defaults_pass_only_when_both_vendors_run_here(self):
        self.agy()
        self.assertEqual(self.flags(), [])
        everything = [(b, line) for b in detect.BUILDERS for line in detect.REVIEWS]
        self.agy(models='')
        self.assertEqual(self.flags(), everything)
        full = self.report(DEFAULTS)
        self.assertTrue(all(f['note'] == 'The check cannot run on another vendor here.' and f['offer'] is None
                            for f in full['flags']))

    def test_a_host_where_only_gemini_runs_flags_every_pair(self):
        self.agy()
        full = self.report(DEFAULTS, parent='gemini-4-neon', models=[])
        self.assertEqual(full['vendors_here'], ['Google'])
        self.assertEqual([(f['builder'], f['line'], f['vendor']) for f in full['flags']],
                         [(b, line, 'Google') for b in detect.BUILDERS for line in detect.REVIEWS])
        self.assertTrue(all(f['offer'] is None for f in full['flags']))

    def test_a_pool_with_no_seat_on_another_vendor_flags_only_the_pool(self):
        self.agy()
        roles = DEFAULTS.replace(
            'arena cross-judge pool: claude-opus-5-5 high or gemini-4-hydrogen high, gemini-4-neon high or '
            'claude-opus-5-5 high', 'arena cross-judge pool: claude-opus-5-5 high, claude-fable-5-2 high')
        self.assertNotEqual(roles, DEFAULTS)
        self.assertEqual(self.flags(roles), [(b, 'arena cross-judge pool') for b in detect.BUILDERS])

    def test_a_seat_on_another_vendor_in_one_line_does_not_stand_in_for_the_other(self):
        self.agy(usage=(FIXTURES / 'agy/agy-1.5.28-usage.json').read_text())
        roles = DEFAULTS.replace(
            'interrogate reviewers: claude-fable-5-2 high or claude-opus-5-5 high or gemini-4-carbon high, '
            'claude-opus-5-5 high or gemini-4-hydrogen high, gemini-4-neon high or claude-opus-5-5 high',
            'interrogate reviewers: claude-opus-5-5 high or gemini-4-hydrogen high, claude-fable-5-2 high')
        self.assertNotEqual(roles, DEFAULTS)
        self.assertEqual(self.flags(roles), [(b, 'interrogate reviewers') for b in detect.BUILDERS])
        self.log.unlink()
        full = self.report(roles)
        flag = full['flags'][0]
        self.assertEqual(flag['same'], [1, 2])
        self.assertEqual((flag['offer']['seat'], flag['offer']['value']),
                         (1, 'gemini-4-hydrogen high or claude-opus-5-5 high'))
        self.assertIn('Offer: seat 1 becomes `gemini-4-hydrogen high or claude-opus-5-5 high`. Gemini Models quota: '
                      'gemini-weekly 24% left, resets 2026-12-17T03:53:50Z, gemini-5h 32% left', detect.render(full))
        self.assertEqual(self.calls().count(['agy', 'usage', '--output-format', 'json']), 1)

    def test_an_inherit_parent_seat_counts_for_no_vendor_and_an_inherit_parent_builder_takes_the_parents(self):
        self.agy()
        roles = ('feature, refactoring: gemini-4-neon xhigh\n'
                 'interrogate reviewers: inherit-parent high, gemini-4-neon high\n')
        self.assertEqual(self.flags(roles), [('feature, refactoring', 'interrogate reviewers')])
        roles = 'feature, refactoring: inherit-parent xhigh\ninterrogate reviewers: claude-opus-5-5 high\n'
        self.assertEqual(self.flags(roles), [('feature, refactoring', 'interrogate reviewers')])
        self.assertEqual(self.flags(roles, parent='gemini-4-neon'), [])
        full = self.report(roles, parent=None)
        self.assertEqual(full['flags'], [])
        same_vendor = detect.render(full).split('## Same-vendor check', 1)[1].split('##', 1)[0]
        self.assertIn('- no --parent given, so an inherit-parent builder has no vendor and is never flagged', same_vendor)

    def test_a_flag_is_shown_with_its_line_and_offer_and_a_missing_line_is_not_checked(self):
        self.agy()
        roles = 'bug-fix: claude-opus-5-5 xhigh\ninterrogate reviewers: claude-opus-5-5 high or gemini-4-neon high\n'
        text = detect.render(self.report(roles))
        self.assertIn('- `interrogate reviewers`: no seat runs on another vendor than bug-fix (Anthropic). Seats on '
                      'that vendor: 1. Offer: seat 1 becomes `gemini-4-neon high or claude-opus-5-5 high`.', text)
        self.assertNotIn('arena cross-judge pool', text)


class StepSixSeats(Stubs):
    USAGE = (FIXTURES / 'agy/agy-1.5.28-usage.json').read_text()

    def test_second_vendor_seats_show_their_route_and_the_quota_agy_usage_reports_read_once(self):
        self.agy(usage=self.USAGE)
        roles = ('swarm workers: gemini-4-hydrogen high or claude-opus-5-5 high\n'
                 'interrogate reviewers: claude-opus-5-5 high, gemini-4-neon high, inherit-parent high\n')
        full = self.report(roles)
        seats = {(s['role'], s['seat']): s for s in full['seats']}
        self.assertEqual(sorted(seats), [('interrogate reviewers', 1), ('interrogate reviewers', 2),
                                         ('interrogate reviewers', 3), ('swarm workers', None)])
        self.assertTrue(seats['swarm workers', None]['second_vendor'])
        self.assertFalse(seats['interrogate reviewers', 1]['second_vendor'])
        self.assertIsNone(seats['interrogate reviewers', 1]['quota'])
        self.assertEqual(seats['interrogate reviewers', 3]['model'], 'inherit-parent')
        quota = seats['interrogate reviewers', 2]['quota']
        self.assertEqual((quota['group'], quota['check']), ('Gemini Models', 'ok'))
        self.assertEqual(self.calls().count(['agy', 'usage', '--output-format', 'json']), 1)
        text = detect.render(full)
        self.assertIn('- interrogate reviewers, seat 2: gemini-4-neon high, Google, through agy, second vendor. '
                      'Gemini Models quota: gemini-weekly 24% left, resets 2026-12-17T03:53:50Z', text)
        self.assertIn('- interrogate reviewers, seat 3: inherit-parent, no vendor.', text)

    def test_an_orca_seat_says_its_quota_is_unobserved_and_unreadable_usage_never_fails(self):
        self.agy()
        self.orca()
        text = detect.render(self.report('interrogate reviewers: gemini-4-neon high\n', 'bot'))
        self.assertIn('through orca --agent antigravity, second vendor. Quota: agy usage unreadable', text)
        self.assertIn("Whether a start through Orca's antigravity agent spends this quota is unobserved", text)
        usage = json.loads(self.USAGE)
        usage['command']['data']['groups'] = [g for g in usage['command']['data']['groups'] if g['name'] != 'Gemini Models']
        self.agy(usage=json.dumps(usage))
        text = detect.render(self.report('interrogate reviewers: gemini-4-neon high\n'))
        self.assertIn('- interrogate reviewers, seat 1: gemini-4-neon high, Google, through agy, second vendor. '
                      'Quota: agy usage lists no Gemini Models group.', text)

    def test_the_command_line_prints_the_four_sections_and_writes_no_bytecode_into_the_plugin(self):
        self.agy(usage=self.USAGE)
        cache = ROOT / 'plugin/adapters/__pycache__'
        existed = cache.exists()
        done = subprocess.run([sys.executable, str(SKILL / 'scripts/detect.py'), '--agent-tool', 'opus,fable',
                               '--parent', 'claude-opus-5-5', '--roles', '-'],
                              input='interrogate reviewers: gemini-4-neon high, claude-opus-5-5 high\n',
                              capture_output=True, text=True, cwd=self.area, env={**os.environ, **self.env})
        self.assertEqual(done.returncode, 0, done.stderr)
        headings = [line for line in done.stdout.splitlines() if line.startswith('## ')]
        self.assertEqual(headings, ['## CLIs found', '## Roles', '## Same-vendor check',
                                    '## Review and second-vendor seats'])
        body = ' '.join((SKILL / 'SKILL.md').read_text().split())
        for heading in headings:
            self.assertIn(f'**{heading[3:]}**', body)
        self.assertEqual(cache.exists(), existed)
        done = subprocess.run([sys.executable, str(SKILL / 'scripts/detect.py'), '--agent-tool', 'opus', '--json'],
                              capture_output=True, text=True, cwd=self.area, env={**os.environ, **self.env})
        self.assertEqual(len(json.loads(done.stdout)['roles']), 9)

    def test_the_command_line_never_prints_the_bot_token_its_own_environment_holds(self):
        for name in ('orca', 'agy'):
            path = self.bin / name
            path.write_text(f'#!{sys.executable}\n' + ECHO_TOKEN)
            path.chmod(0o755)
        installed = self.area / 'installed.json'
        installed.write_text((FIXTURES / 'orca/orca-1.4.306-agent-installed.json').read_text())
        token = 'SENTINEL-bot-token-5e1d'
        env = {key: value for key, value in os.environ.items() if key not in detect.PANE_VARIABLES}
        env.update(self.env, STUB_INSTALLED=str(installed), ORCA_BOT_TOOLS_TOKEN=token)
        for extra in ([], ['--json']):
            with self.subTest(extra=extra):
                done = subprocess.run([sys.executable, str(SKILL / 'scripts/detect.py'), '--agent-tool', 'opus',
                                       '--parent', 'claude-opus-5-5', *extra], capture_output=True, text=True,
                                      cwd=self.area, env=env)
                self.assertEqual(done.returncode, 0, done.stderr)
                self.assertIn('an Orca bot' if not extra else '"context": "bot"', done.stdout)
                self.assertIn('gemini-4-hydrogen', done.stdout)
                self.assertNotIn(token, done.stdout + done.stderr)

if __name__ == '__main__':
    unittest.main()
