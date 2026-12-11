"""The headless worker runner, driven through stub claude and agy executables."""
import json
import os
from pathlib import Path
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'plugin/adapters'))
from runtime import worker

SCHEMA = {'type': 'object', 'properties': {'status': {'type': 'string', 'enum': ['done', 'blocked']},
                                           'summary': {'type': 'string'}},
          'required': ['status', 'summary']}

STUB = '''import json, os, subprocess, sys, time
from pathlib import Path
if sys.argv[1:2] == ['usage']:
    Path(os.environ['STUB_ARGV'] + '.usage').write_text(json.dumps(sys.argv[1:]))
    sys.stdout.write(Path(os.environ['STUB_USAGE']).read_text() if os.environ.get('STUB_USAGE') else '')
    sys.exit(0 if os.environ.get('STUB_USAGE') else 1)
Path(os.environ['STUB_ARGV']).write_text(json.dumps(sys.argv[1:]))
if '--mcp-config' in sys.argv:
    Path(os.environ['STUB_ARGV'] + '.mcp').write_text(Path(sys.argv[sys.argv.index('--mcp-config') + 1]).read_text())
if os.environ.get('STUB_CHILD'):
    child = subprocess.Popen(['sleep', '30'])
    Path(os.environ['STUB_CHILD']).write_text(str(child.pid))
time.sleep(float(os.environ.get('STUB_SLEEP', '0')))
sys.stdout.write(Path(os.environ['STUB_OUT']).read_text())
sys.stderr.write(os.environ.get('STUB_ERR', ''))
'''


def claude_result(**fields):
    base = {'type': 'result', 'subtype': 'success', 'is_error': False, 'result': 'ok',
            'structured_output': {'status': 'done', 'summary': 'main'}, 'permission_denials': [],
            'usage': {'input_tokens': 4, 'output_tokens': 192, 'cache_read_input_tokens': 41358,
                      'cache_creation_input_tokens': 0},
            'total_cost_usd': 0.0061, 'num_turns': 3, 'session_id': 's-1'}
    base.update(fields)
    return base


def agy_result(**fields):
    base = {'conversation_id': 'c-1', 'status': 'SUCCESS', 'response': '{"status":"done","summary":"main"}',
            'structured_output': {'status': 'done', 'summary': 'main'}, 'num_turns': 1,
            'usage': {'input_tokens': 19906, 'output_tokens': 433, 'cache_read_tokens': 26955}}
    base.update(fields)
    return base


USAGE = json.loads((ROOT / 'tests/fixtures/agy/agy-1.5.28-usage.json').read_text())


def usage_with(**fractions):
    usage = json.loads(json.dumps(USAGE))
    for group in usage['command']['data']['groups']:
        for bucket in group['buckets']:
            if bucket['id'] in fractions:
                bucket['remaining_fraction'] = fractions[bucket['id']]
    return usage


def flag(cmd, name):
    return cmd[cmd.index(name) + 1]


class Fixture(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix='hstack-worker-')
        self.addCleanup(temp.cleanup)
        self.area = Path(temp.name).resolve()
        self.bin = self.area / 'bin'
        self.bin.mkdir()
        for name in ('claude', 'agy'):
            path = self.bin / name
            path.write_text(f'#!{sys.executable}\n' + STUB)
            path.chmod(0o755)
        (self.area / 'brief.md').write_text('Run `git status` and return the branch name.\n')
        (self.area / 'schema.json').write_text(json.dumps(SCHEMA))
        (self.area / 'ws').mkdir()
        self.env = {'PATH': str(self.bin) + os.pathsep + os.environ['PATH'],
                    'STUB_ARGV': str(self.area / 'argv.json'), 'STUB_OUT': str(self.area / 'stdout.txt')}

    def job(self, harness='claude', **fields):
        job = {'id': 'job-1', 'harness': harness, 'brief': str(self.area / 'brief.md'), 'cwd': str(self.area / 'ws'),
               'model': 'claude-sonnet-5-5' if harness == 'claude' else 'gemini-4-hydrogen', 'effort': 'low',
               'access': 'read', 'schema_path': str(self.area / 'schema.json'), 'out_dir': str(self.area / 'out'),
               'timeout_s': 60}
        job.update(fields)
        return job

    def run_stub(self, job, stdout, **env):
        Path(self.env['STUB_OUT']).write_text(stdout if isinstance(stdout, str) else json.dumps(stdout))
        with patch.dict(os.environ, {**self.env, **env}):
            result = worker.run_job(job)
        status = json.loads((Path(job['out_dir']) / f"{job['id']}.status.json").read_text())
        self.assertEqual(status, json.loads(json.dumps(result)))
        return result

    def command(self, job):
        return worker.build_command(job, 'the brief', json.dumps(SCHEMA))


class CommandTable(Fixture):
    def test_claude_maps_each_access_level_and_always_denies_instead_of_prompting(self):
        expected = {'read': ('dontAsk', 'Read,Glob,Grep'), 'edit': ('acceptEdits', None),
                    'owner-approved': ('bypassPermissions', None)}
        for access, (mode, tools) in expected.items():
            with self.subTest(access=access):
                cmd = self.command(self.job(access=access))
                self.assertEqual(cmd[1:3], ['-p', 'the brief'])
                self.assertEqual(flag(cmd, '--permission-mode'), mode)
                self.assertEqual(flag(cmd, '--allowedTools') if '--allowedTools' in cmd else None, tools)
                self.assertEqual(flag(cmd, '--permission-prompts'), 'none')
                self.assertEqual(flag(cmd, '--output-format'), 'json')
                self.assertEqual(json.loads(flag(cmd, '--json-schema')), SCHEMA)
                self.assertEqual(flag(cmd, '--max-turns'), '12')
                self.assertIn('--no-session-persistence', cmd)
                self.assertNotIn('--plugin-dir', cmd)

    def test_claude_merges_allow_rules_into_one_tool_list_and_passes_the_plugin_dir(self):
        cmd = self.command(self.job(allow=['Bash(git status:*)'], plugin_dir='/opt/hstack/plugin', max_turns=4))
        self.assertEqual(cmd.count('--allowedTools'), 1)
        self.assertEqual(flag(cmd, '--allowedTools'), 'Read,Glob,Grep,Bash(git status:*)')
        self.assertEqual(flag(cmd, '--plugin-dir'), '/opt/hstack/plugin')
        self.assertEqual(flag(cmd, '--max-turns'), '4')
        edit = self.command(self.job(access='edit', allow=['Bash(git status:*)']))
        self.assertEqual(flag(edit, '--allowedTools'), 'Bash(git status:*)')

    def test_antigravity_maps_access_and_never_passes_add_dir_or_auto_mode(self):
        expected = {'read': ['--mode', 'plan'], 'edit': ['--mode', 'accept-edits'],
                    'owner-approved': ['--dangerously-skip-permissions']}
        for access, flags in expected.items():
            for allow in ([], ['command(git status)']):
                with self.subTest(access=access, allow=allow):
                    cmd = self.command(self.job('antigravity', access=access, allow=allow))
                    self.assertEqual(cmd[1:3], ['-p', 'the brief'])
                    self.assertEqual(cmd[cmd.index(flags[0]):cmd.index(flags[0]) + len(flags)], flags)
                    self.assertNotIn('--add-dir', cmd)
                    self.assertNotIn('auto', cmd)
                    self.assertNotIn('--effort', cmd)
                    self.assertEqual(flag(cmd, '--json-schema'), str(self.area / 'schema.json'))
                    self.assertEqual(flag(cmd, '--print-timeout'), '60s')
                    if allow:
                        self.assertEqual(json.loads(flag(cmd, '--settings')),
                                         {'permissions': {'allow': ['command(git status)']}})
                    else:
                        self.assertNotIn('--settings', cmd)

    def test_antigravity_model_ids_keep_an_effort_suffix_or_gain_the_jobs_effort(self):
        for model, effort, expected in [('gemini-4-hydrogen', 'low', 'gemini-4-hydrogen-low'),
                                        ('gemini-4-neon-xhigh', 'low', 'gemini-4-neon-xhigh'),
                                        ('gemini-4-carbon-medium', 'high', 'gemini-4-carbon-medium'),
                                        ('claude-sonnet-5-5', 'high', 'claude-sonnet-5-5-high')]:
            with self.subTest(model=model):
                cmd = self.command(self.job('antigravity', model=model, effort=effort))
                self.assertEqual(flag(cmd, '--model'), expected)


class Classification(Fixture):
    def test_an_agy_success_that_denied_a_tool_is_denied(self):
        for label, fields, stderr in [
                ('denied_actions', {'response': '', 'structured_output': None,
                                    'denied_actions': [{'action': 'command', 'display_name': 'Bash'}]}, ''),
                ('stderr only', {'response': '', 'structured_output': None},
                 'jetski: no output produced, so it was auto-denied.')]:
            with self.subTest(label):
                result = self.run_stub(self.job('antigravity', access='edit'), agy_result(**fields), STUB_ERR=stderr)
                self.assertEqual(result['state'], 'denied')
                self.assertEqual(result['exit'], 0)
                self.assertTrue(result['denials'])

    def test_a_claude_error_reported_with_subtype_success_fails(self):
        for label, fields, reason in [
                ('is_error and api_error', {'is_error': True, 'api_error': 'no_credential',
                                            'result': 'Not logged in', 'structured_output': None}, 'no_credential'),
                ('api_error alone', {'api_error': 'overloaded'}, 'overloaded'),
                ('is_error alone', {'is_error': True, 'result': 'Not logged in'}, 'Not logged in'),
                ('an error subtype', {'subtype': 'error_max_turns'}, 'error_max_turns')]:
            with self.subTest(label):
                result = self.run_stub(self.job(), claude_result(**fields))
                self.assertEqual(result['state'], 'failed')
                self.assertIn(reason, result['reason'])

    def test_denials_win_then_harness_errors_then_the_workers_own_status(self):
        def parsed(**fields):
            base = dict(harness_error='', structured={'status': 'done', 'summary': 'main'}, text='',
                        denials=[], usage={}, session=None)
            base.update(fields)
            return worker.Parsed(**base)
        for label, value, expected in [
                ('denial and error', parsed(denials=['Bash'], harness_error='boom'), ('denied', 'permission denials: Bash')),
                ('error', parsed(harness_error='agy reported status ERROR'), ('failed', 'agy reported status ERROR')),
                ('no structured output', parsed(structured=None), ('failed', 'no structured_output')),
                ('an unknown status', parsed(structured={'status': 'maybe'}),
                 ('failed', 'structured_output has no done or blocked status')),
                ('blocked', parsed(structured={'status': 'blocked', 'summary': 'needs git'}), ('blocked', 'needs git')),
                ('done', parsed(), ('done', 'main'))]:
            with self.subTest(label):
                self.assertEqual(worker.classify(value), expected)
                self.assertIn(expected[0], worker.STATES)

    def test_the_last_result_event_wins_when_claude_prints_several(self):
        first = claude_result(structured_output=None, result='The subagent is still running')
        last = claude_result(structured_output={'status': 'done', 'summary': 'second'})
        for label, stdout in [('two objects', json.dumps(first) + '\n' + json.dumps(last) + '\n'),
                              ('a JSON array of events', json.dumps([{'type': 'system'}, first, last, {'type': 'other'}])),
                              ('a stray text line first', 'warning: something\n' + json.dumps(last))]:
            with self.subTest(label):
                result = self.run_stub(self.job(), stdout)
                self.assertEqual((result['state'], result['reason']), ('done', 'second'))

    def test_stdout_that_is_not_json_fails_and_keeps_the_raw_output(self):
        result = self.run_stub(self.job(), 'Error: unknown option --permission-prompts\n')
        self.assertEqual(result['state'], 'failed')
        self.assertIn('stdout is not JSON', result['reason'])
        self.assertEqual((self.area / 'out/job-1.raw.json').read_text(), 'Error: unknown option --permission-prompts\n')


class RunJob(Fixture):
    def test_a_done_run_writes_raw_output_stderr_and_the_status_file(self):
        result = self.run_stub(self.job('antigravity', access='edit', allow=['command(git status)']), agy_result(),
                               STUB_ERR='log line')
        self.assertEqual((result['state'], result['reason']), ('done', 'main'))
        self.assertEqual(sorted(p.name for p in (self.area / 'out').iterdir()),
                         ['job-1.raw.json', 'job-1.status.json', 'job-1.stderr.txt'])
        self.assertEqual((self.area / 'out/job-1.stderr.txt').read_text(), 'log line')
        argv = json.loads((self.area / 'argv.json').read_text())
        self.assertNotIn('--add-dir', argv)
        self.assertEqual(result['argv_flags'], [a for a in argv[2:] if a.startswith('--')])
        self.assertEqual(result['usage']['input'], 19906)
        self.assertEqual(result['session'], 'c-1')

    def test_a_failed_rename_leaves_no_status_file(self):
        Path(self.env['STUB_OUT']).write_text(json.dumps(claude_result()))
        with patch.dict(os.environ, self.env), patch.object(worker.os, 'replace', side_effect=OSError('disk full')):
            with self.assertRaises(OSError):
                worker.run_job(self.job())
        self.assertFalse((self.area / 'out/job-1.status.json').exists())
        self.assertTrue((self.area / 'out/job-1.raw.json').exists())

    @unittest.skipUnless(os.name == 'posix', 'process groups are POSIX')
    def test_a_run_past_its_deadline_times_out_and_its_process_group_dies(self):
        pid_file = self.area / 'child.pid'
        started = time.monotonic()
        with patch.object(worker, 'GRACE_S', 0):
            result = self.run_stub(self.job(timeout_s=1), claude_result(), STUB_SLEEP='30', STUB_CHILD=str(pid_file))
        self.assertLess(time.monotonic() - started, 15)
        self.assertEqual(result['state'], 'timeout')
        self.assertIsNone(result['exit'])
        pid = int(pid_file.read_text())
        for _ in range(50):
            try:
                os.kill(pid, 0)
            except ProcessLookupError:
                break
            time.sleep(0.1)
        else:
            self.fail('the harness child outlived the timeout')

    def test_a_missing_cli_fails_with_its_name(self):
        result = self.run_stub(self.job(), claude_result(), PATH=str(self.area / 'empty'))
        self.assertEqual(result['state'], 'failed')
        self.assertIn('could not start claude', result['reason'])

    def test_main_rejects_a_bad_job_without_a_status_file(self):
        bad = self.job(access='auto')
        path = self.area / 'job.json'
        for label, job, message in [('unknown access', bad, 'unknown access auto'),
                                    ('missing field', {k: v for k, v in bad.items() if k != 'cwd'}, 'job is missing cwd'),
                                    ('unknown harness', self.job(harness='codex'), 'unknown harness codex')]:
            with self.subTest(label):
                path.write_text(json.dumps(job))
                with patch('sys.stderr') as stderr:
                    self.assertEqual(worker.main([str(path)]), 2)
                self.assertIn(message, ''.join(call.args[0] for call in stderr.write.call_args_list))
                self.assertFalse((self.area / 'out').exists())

    def test_main_runs_the_job_and_returns_zero_whatever_the_state(self):
        path = self.area / 'job.json'
        path.write_text(json.dumps(self.job()))
        Path(self.env['STUB_OUT']).write_text(json.dumps(claude_result(permission_denials=[{'tool_name': 'Bash'}])))
        with patch.dict(os.environ, self.env), patch('sys.stdout'):
            self.assertEqual(worker.main([str(path)]), 0)
        status = json.loads((self.area / 'out/job-1.status.json').read_text())
        self.assertEqual((status['state'], status['denials']), ('denied', ['Bash']))


class StartupTrim(Fixture):
    TRIM = ['--setting-sources', 'project', '--strict-mcp-config', '--mcp-config']

    def argv(self):
        return json.loads((self.area / 'argv.json').read_text())

    def test_a_claude_job_loads_no_user_settings_or_mcp_server_by_default(self):
        self.run_stub(self.job(plugin_dir='/opt/hstack/plugin'), claude_result())
        argv = self.argv()
        start = argv.index('--setting-sources')
        self.assertEqual(argv[start:start + 4], self.TRIM)
        self.assertEqual(json.loads((self.area / 'argv.json.mcp').read_text()), {'mcpServers': {}})
        self.assertFalse(Path(argv[start + 4]).exists())
        self.assertEqual(flag(argv, '--plugin-dir'), '/opt/hstack/plugin')
        self.assertNotIn('--bare', argv)

    def test_trim_claude_false_and_antigravity_jobs_keep_the_full_setup(self):
        for job in (self.job(trim_claude=False), self.job('antigravity', skip_quota_check=True)):
            with self.subTest(harness=job['harness']):
                self.run_stub(job, claude_result() if job['harness'] == 'claude' else agy_result())
                argv = self.argv()
                for name in ('--setting-sources', '--strict-mcp-config', '--mcp-config'):
                    self.assertNotIn(name, argv)
                self.assertFalse((self.area / 'argv.json.mcp').exists())

    def test_the_temporary_mcp_config_is_removed_when_a_run_fails(self):
        Path(self.env['STUB_OUT']).write_text(json.dumps(claude_result()))
        made = []
        real = worker.empty_mcp_config

        def record():
            made.append(real())
            return made[-1]
        with patch.dict(os.environ, self.env), patch.object(worker, 'empty_mcp_config', record), \
                patch.object(worker.os, 'replace', side_effect=OSError('disk full')):
            with self.assertRaises(OSError):
                worker.run_job(self.job())
        with patch.dict(os.environ, {**self.env, 'PATH': str(self.area / 'empty')}), \
                patch.object(worker, 'empty_mcp_config', record):
            self.assertEqual(worker.run_job(self.job(id='job-2'))['state'], 'failed')
        self.assertEqual(len(made), 2)
        for path in made:
            self.assertFalse(Path(path).exists(), path)


class Quota(Fixture):
    def test_the_recorded_usage_maps_gemini_and_claude_models_to_their_pools(self):
        for model, group, ids in [('gemini-4-hydrogen-low', 'Gemini Models', ['gemini-weekly', 'gemini-5h']),
                                  ('gemini-4-carbon-high', 'Gemini Models', ['gemini-weekly', 'gemini-5h']),
                                  ('claude-sonnet-5-5-low', 'Claude and GPT models', ['3p-weekly', '3p-5h'])]:
            with self.subTest(model=model):
                report = worker.check_quota(model, USAGE)
                self.assertEqual((report['available'], report['check'], report['group']), (True, 'ok', group))
                self.assertEqual([b['id'] for b in report['buckets']], ids)
        self.assertEqual(worker.check_quota('gemini-4-hydrogen-low', USAGE)['buckets'][1],
                         {'id': 'gemini-5h', 'remaining_fraction': 0.3175433874130249,
                          'reset_time': '2026-12-11T04:53:50Z'})

    def test_an_empty_bucket_makes_its_pool_unavailable_and_names_the_reset(self):
        for label, fractions, model, reason in [
                ('gemini 5h', {'gemini-5h': 0}, 'gemini-4-neon-xhigh', 'gemini-5h at 0%, resets 2026-12-11T04:53:50Z'),
                ('gemini weekly', {'gemini-weekly': 0.0}, 'gemini-4-hydrogen-low',
                 'gemini-weekly at 0%, resets 2026-12-17T03:53:50Z'),
                ('claude 5h with no reset time', {'3p-5h': 0}, 'claude-opus-5-5-high', '3p-5h at 0%, resets no reset shown')]:
            with self.subTest(label):
                report = worker.check_quota(model, usage_with(**fractions))
                self.assertEqual((report['available'], report['check'], report['reason']), (False, 'exhausted', reason))
        self.assertTrue(worker.check_quota('gemini-4-hydrogen-low', usage_with(**{'3p-5h': 0}))['available'])

    def test_an_unknown_model_or_unreadable_usage_never_blocks(self):
        report = worker.check_quota('orchestrator-argon', USAGE)
        self.assertEqual((report['available'], report['check'], report['group']), (True, 'unknown-model', None))
        missing = usage_with()
        del missing['command']['data']['groups'][0]['buckets'][1]['remaining_fraction']
        for label, usage in [('no command', {'status': 'SUCCESS'}), ('no group', {'command': {'data': {'groups': []}}}),
                             ('a bucket without a fraction', missing), ('not an object', [])]:
            with self.subTest(label):
                report = worker.check_quota('gemini-4-hydrogen-low', usage)
                self.assertEqual((report['available'], report['check']), (True, 'unreadable'))
        with patch.dict(os.environ, self.env):
            report = worker.check_quota('gemini-4-hydrogen-low')
        self.assertEqual((report['available'], report['check']), (True, 'unreadable'))

    def test_an_exhausted_pool_blocks_an_antigravity_job_before_it_runs(self):
        usage = self.area / 'usage.json'
        usage.write_text(json.dumps(usage_with(**{'gemini-5h': 0})))
        result = self.run_stub(self.job('antigravity'), agy_result(), STUB_USAGE=str(usage))
        self.assertEqual(result['state'], 'blocked')
        self.assertEqual(result['quota_check'], 'exhausted')
        self.assertEqual(result['reason'], 'agy quota: gemini-5h at 0%, resets 2026-12-11T04:53:50Z')
        self.assertEqual(json.loads((self.area / 'argv.json.usage').read_text()), ['usage', '--output-format', 'json'])
        self.assertFalse((self.area / 'argv.json').exists())
        self.assertEqual(sorted(p.name for p in (self.area / 'out').iterdir()), ['job-1.status.json'])

    def test_a_skipped_or_unreadable_check_still_runs_the_job(self):
        empty, healthy = self.area / 'empty.json', self.area / 'healthy.json'
        empty.write_text(json.dumps(usage_with(**{'gemini-5h': 0})))
        healthy.write_text(json.dumps(USAGE))
        for label, fields, env, check in [('skipped', {'skip_quota_check': True}, {'STUB_USAGE': str(empty)}, 'skipped'),
                                          ('unreadable', {}, {}, 'unreadable'),
                                          ('healthy', {}, {'STUB_USAGE': str(healthy)}, 'ok')]:
            with self.subTest(label):
                result = self.run_stub(self.job('antigravity', **fields), agy_result(), **env)
                self.assertEqual((result['state'], result['quota_check']), ('done', check))
        self.assertNotIn('quota_check', self.run_stub(self.job(), claude_result()))

    def test_the_check_quota_flag_prints_the_report(self):
        usage = self.area / 'usage.json'
        usage.write_text(json.dumps(usage_with(**{'3p-5h': 0})))
        with patch.dict(os.environ, {**self.env, 'STUB_USAGE': str(usage)}), patch('sys.stdout') as stdout:
            self.assertEqual(worker.main(['--check-quota', 'claude-sonnet-5-5-low']), 0)
        report = json.loads(''.join(call.args[0] for call in stdout.write.call_args_list))
        self.assertEqual({k: report[k] for k in ('available', 'group', 'reason')},
                         {'available': False, 'group': 'Claude and GPT models', 'reason': '3p-5h at 0%, resets no reset shown'})
        self.assertEqual([b['id'] for b in report['buckets']], ['3p-weekly', '3p-5h'])


if __name__ == '__main__':
    unittest.main()
