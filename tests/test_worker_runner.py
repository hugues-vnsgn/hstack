import importlib.util
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time
import unittest
import unittest.mock
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
WORKER = ROOT / 'plugin/adapters/worker.py'
SPEC = importlib.util.spec_from_file_location('hstack_worker', WORKER)
worker = importlib.util.module_from_spec(SPEC)
WRITES, sys.dont_write_bytecode = sys.dont_write_bytecode, True
SPEC.loader.exec_module(worker)
sys.dont_write_bytecode = WRITES

SCHEMA = {'type': 'object', 'properties': {'status': {'type': 'string', 'enum': ['done', 'blocked']},
                                           'summary': {'type': 'string'}},
          'required': ['status', 'summary']}

STUB = '''import json, os, subprocess, sys, tempfile, time
from pathlib import Path
if sys.argv[1:2] == ['usage']:
    Path(os.environ['STUB_ARGV'] + '.usage').write_text(json.dumps(sys.argv[1:]))
    Path(os.environ['STUB_ARGV'] + '.usage.env').write_text(json.dumps(dict(os.environ)))
    sys.stdout.write(Path(os.environ['STUB_USAGE']).read_text() if os.environ.get('STUB_USAGE') else '')
    sys.exit(0 if os.environ.get('STUB_USAGE') else 1)
Path(os.environ['STUB_ARGV'] + '.pid').write_text(str(os.getpid()))
Path(os.environ['STUB_ARGV']).write_text(json.dumps(sys.argv[1:]))
Path(os.environ['STUB_ARGV'] + '.env').write_text(json.dumps(dict(os.environ)))
time.sleep(float(os.environ.get('STUB_READ_DELAY', '0')))
Path(os.environ['STUB_ARGV'] + '.stdin').write_text(sys.stdin.read())
Path(os.environ['STUB_ARGV'] + '.tmp').write_text(json.dumps(sorted(os.listdir(tempfile.gettempdir()))))
if os.environ.get('STUB_CHILD'):
    child = subprocess.Popen(['sleep', '30'])
    Path(os.environ['STUB_CHILD']).write_text(str(child.pid))
if os.environ.get('STUB_DETACH'):
    detached = subprocess.Popen(['sleep', os.environ['STUB_DETACH']], start_new_session=True)
    Path(os.environ['STUB_ARGV'] + '.detached').write_text(str(detached.pid))
time.sleep(float(os.environ.get('STUB_SLEEP', '0')))
sys.stdout.write(Path(os.environ['STUB_OUT']).read_text())
sys.stderr.write(os.environ.get('STUB_ERR', ''))
sys.exit(int(os.environ.get('STUB_EXIT', '0')))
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

    def raw_job(self, harness='claude', **fields):
        job = {'id': 'job-1', 'harness': harness, 'brief': str(self.area / 'brief.md'), 'cwd': str(self.area / 'ws'),
               'model': 'claude-sonnet-5-5' if harness == 'claude' else 'gemini-4-hydrogen', 'effort': 'low',
               'access': 'read', 'schema_path': str(self.area / 'schema.json'), 'out_dir': str(self.area / 'out'),
               'timeout_s': 60}
        job.update(fields)
        return job

    def job(self, harness='claude', **fields):
        return worker.check_job(self.raw_job(harness, **fields))

    def run_stub(self, job, stdout, **env):
        Path(self.env['STUB_OUT']).write_text(stdout if isinstance(stdout, str) else json.dumps(stdout))
        with patch.dict(os.environ, {**self.env, **env}):
            result = worker.run_job(job)
        status = json.loads((Path(job['out_dir']) / f"{job['id']}.status.json").read_text())
        self.assertEqual(status, json.loads(json.dumps(result)))
        self.assertLessEqual(set(status), set(worker.Result.__annotations__))
        return result

    def command(self, job):
        return worker.build_command(job, 'the brief', json.dumps(SCHEMA))[0]


class CommandTable(Fixture):
    def test_claude_maps_each_access_level_and_always_denies_instead_of_prompting(self):
        expected = {'read': ('dontAsk', 'Read,Glob,Grep'), 'edit': ('acceptEdits', None),
                    'owner-approved': ('bypassPermissions', None)}
        for access, (mode, tools) in expected.items():
            with self.subTest(access=access):
                cmd, stdin = worker.build_command(self.job(access=access), 'the brief', json.dumps(SCHEMA))
                self.assertEqual((cmd[1], stdin), ('-p', 'the brief'))
                self.assertNotIn('the brief', cmd)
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
                    cmd, stdin = worker.build_command(self.job('antigravity', access=access, allow=allow),
                                                      'the brief', json.dumps(SCHEMA))
                    self.assertEqual((cmd[1:3], stdin), (['-p', 'the brief'], None))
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
                                        ('gemini-4-neon-xhigh', 'xhigh', 'gemini-4-neon-xhigh'),
                                        ('gemini-4-carbon-medium', 'medium', 'gemini-4-carbon-medium'),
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
                self.assertEqual(worker.classify(value, 0), expected)
                self.assertIn(expected[0], worker.STATES)
        self.assertEqual(worker.classify(parsed(denials=['Bash']), 1), ('denied', 'permission denials: Bash'))
        self.assertEqual(worker.classify(parsed(harness_error='boom'), 1), ('failed', 'boom'))

    def test_a_done_result_from_a_cli_that_exited_non_zero_fails(self):
        for harness, stdout in [('antigravity', agy_result(structured_output={'status': 'done', 'summary': 'ok'})),
                                ('claude', claude_result())]:
            with self.subTest(harness=harness):
                result = self.run_stub(self.job(harness, skip_quota_check=True), stdout, STUB_EXIT='1')
                self.assertEqual((result['state'], result['exit'], result['reason']), ('failed', 1, 'harness exited 1'))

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

    def test_a_failed_rename_leaves_no_status_or_temporary_file(self):
        Path(self.env['STUB_OUT']).write_text(json.dumps(claude_result()))
        with patch.dict(os.environ, self.env), patch.object(worker.os, 'replace', side_effect=OSError('disk full')):
            with self.assertRaises(OSError):
                worker.run_job(self.job())
        self.assertEqual(sorted(p.name for p in (self.area / 'out').iterdir()), ['job-1.raw.json', 'job-1.stderr.txt'])

    def test_a_status_file_never_carries_the_internal_harness_error(self):
        result = self.run_stub(self.job(), claude_result(is_error=True, result='Not logged in'))
        self.assertEqual(result['state'], 'failed')
        self.assertNotIn('harness_error', result)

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

    @unittest.skipUnless(os.name == 'posix', 'process groups are POSIX')
    def test_a_timeout_stays_a_timeout_when_the_group_kill_is_refused(self):
        with patch.object(worker, 'GRACE_S', 0), patch.object(worker.os, 'killpg', side_effect=PermissionError(1, 'no')):
            result = self.run_stub(self.job(timeout_s=0.5), claude_result(), STUB_SLEEP='1.5')
        self.assertEqual((result['state'], result['exit']), ('timeout', None))
        self.assertNotIn('could not start', result['reason'])

    @unittest.skipUnless(os.name == 'posix', 'process groups are POSIX')
    def test_a_detached_descendant_holding_stdout_does_not_hold_the_timeout(self):
        started = time.monotonic()
        with patch.object(worker, 'GRACE_S', 0):
            result = self.run_stub(self.job(timeout_s=0.5), claude_result(), STUB_SLEEP='30', STUB_DETACH='5')
        self.assertLess(time.monotonic() - started, 4)
        self.assertEqual((result['state'], result['exit']), ('timeout', None))

    @unittest.skipUnless(os.name == 'posix', 'process groups are POSIX')
    def test_a_cli_that_exits_with_a_result_while_a_descendant_holds_stdout_is_done(self):
        started = time.monotonic()
        with patch.object(worker, 'GRACE_S', 0):
            result = self.run_stub(self.job(timeout_s=8), claude_result(), STUB_DETACH='30')
        os.kill(int((self.area / 'argv.json.detached').read_text()), signal.SIGKILL)
        self.assertLess(time.monotonic() - started, 6)
        self.assertEqual((result['state'], result['exit'], result['reason']), ('done', 0, 'main'))

    @unittest.skipUnless(os.name == 'posix', 'SIGHUP is POSIX')
    def test_a_stopped_runner_kills_its_cli_and_never_writes_an_mcp_file(self):
        for signum in (signal.SIGTERM, signal.SIGHUP):
            with self.subTest(signal=signum.name):
                for name in ('argv.json', 'argv.json.pid', 'argv.json.tmp'):
                    (self.area / name).unlink(missing_ok=True)
                path = self.area / 'job.json'
                path.write_text(json.dumps(self.job()))
                Path(self.env['STUB_OUT']).write_text(json.dumps(claude_result()))
                runner = subprocess.Popen([sys.executable, '-B', str(WORKER), str(path)],
                                          env={**os.environ, **self.env, 'STUB_SLEEP': '30', 'TMPDIR': str(self.area)},
                                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                for _ in range(100):
                    if (self.area / 'argv.json.tmp').exists():
                        break
                    time.sleep(0.1)
                runner.send_signal(signum)
                self.assertEqual(runner.wait(timeout=10), 128 + signum)
                during = json.loads((self.area / 'argv.json.tmp').read_text())
                self.assertEqual([name for name in during if name.startswith('hstack-worker-mcp-')], [])
                self.assertEqual(list(self.area.glob('hstack-worker-mcp-*')), [])
                pid = int((self.area / 'argv.json.pid').read_text())
                for _ in range(50):
                    try:
                        os.kill(pid, 0)
                    except ProcessLookupError:
                        break
                    time.sleep(0.1)
                else:
                    self.fail('the CLI outlived its runner')

    def test_a_claude_brief_goes_on_stdin_so_a_leading_dash_never_reads_as_a_flag(self):
        brief = '---\nrole: reader\n---\nRead README.md and return its second line.\n'
        (self.area / 'brief.md').write_text(brief)
        for harness, stdout, argv_brief, stdin in [('claude', claude_result(), False, brief),
                                                   ('antigravity', agy_result(), True, '')]:
            with self.subTest(harness=harness):
                result = self.run_stub(self.job(harness, skip_quota_check=True), stdout)
                self.assertEqual(result['state'], 'done')
                self.assertEqual(brief in json.loads((self.area / 'argv.json').read_text()), argv_brief)
                self.assertEqual((self.area / 'argv.json.stdin').read_text(), stdin)
                self.assertNotIn(brief, result['argv_flags'])

    def test_a_brief_larger_than_the_pipe_reaches_a_cli_that_starts_reading_late(self):
        brief = ''.join(f'line {n} of a long brief\n' for n in range(16000))
        self.assertGreater(len(brief), 256 * 1024)
        (self.area / 'brief.md').write_text(brief)
        with patch.object(worker, 'POLL_S', 0.2), patch.object(worker, 'GRACE_S', 0):
            result = self.run_stub(self.job(timeout_s=10), claude_result(), STUB_READ_DELAY='1.5')
        self.assertEqual((result['state'], result['exit']), ('done', 0))
        self.assertEqual((self.area / 'argv.json.stdin').read_text(), brief)

    def test_a_missing_cli_fails_with_its_name(self):
        result = self.run_stub(self.job(), claude_result(), PATH=str(self.area / 'empty'))
        self.assertEqual(result['state'], 'failed')
        self.assertIn('could not start claude', result['reason'])

    def run_main(self, job):
        path = self.area / 'job.json'
        path.write_text(job if isinstance(job, str) else json.dumps(job))
        with patch.dict(os.environ, self.env), patch('sys.stderr') as stderr, patch('sys.stdout'):
            code = worker.main([str(path)])
        return code, ''.join(call.args[0] for call in stderr.write.call_args_list)

    def test_a_bad_job_with_an_id_and_out_dir_ends_failed_with_the_reason(self):
        bad = self.raw_job(access='auto')
        for label, job, message in [
                ('unknown access', bad, 'unknown access auto'),
                ('missing field', {k: v for k, v in bad.items() if k != 'cwd'}, 'job is missing cwd'),
                ('unknown harness', self.raw_job(harness='codex'), 'unknown harness codex'),
                ('missing brief', self.raw_job(brief=str(self.area / 'gone.md')), 'gone.md'),
                ('missing schema', self.raw_job(schema_path=str(self.area / 'gone.json')), 'gone.json'),
                ('a null field', self.raw_job(cwd=None), 'non-empty string in cwd'),
                ('an empty field', self.raw_job(model=''), 'non-empty string in model'),
                ('unknown effort', self.raw_job(effort='max'), 'unknown effort max'),
                ('a model at another effort', self.raw_job('antigravity', model='gemini-4-neon-high'),
                 'model gemini-4-neon-high does not run at effort low'),
                ('null allow is no rules, a string is not', self.raw_job(allow='Read'), 'allow must be a list of strings'),
                ('allow holding a number', self.raw_job(allow=[1]), 'allow must be a list of strings'),
                ('null timeout', self.raw_job(timeout_s=None), 'timeout_s must be a positive number'),
                ('string timeout', self.raw_job(timeout_s='600'), 'timeout_s must be a positive number'),
                ('boolean timeout', self.raw_job(timeout_s=True), 'timeout_s must be a positive number'),
                ('zero timeout', self.raw_job(timeout_s=0), 'timeout_s must be a positive number'),
                ('fractional turns', self.raw_job(max_turns=1.5), 'max_turns must be a positive integer'),
                ('boolean turns', self.raw_job(max_turns=True), 'max_turns must be a positive integer'),
                ('a string flag', self.raw_job(trim_claude='false'), 'true or false in trim_claude'),
                ('a null flag', self.raw_job(skip_quota_check=None), 'true or false in skip_quota_check')]:
            with self.subTest(label):
                status_path = self.area / 'out/job-1.status.json'
                status_path.unlink(missing_ok=True)
                code, stderr = self.run_main(job)
                self.assertEqual(code, 0)
                self.assertIn(message, stderr)
                status = json.loads(status_path.read_text())
                self.assertEqual((status['id'], status['state'], status['exit']), ('job-1', 'failed', None))
                self.assertIn(message, status['reason'])
                self.assertLessEqual(set(status), set(worker.Result.__annotations__))
                self.assertFalse((self.area / 'argv.json').exists())

    def test_a_job_without_an_id_or_out_dir_exits_2_without_a_status_file(self):
        for label, job, message in [
                ('not JSON', '{"id": ', 'Expecting value'),
                ('not an object', '[]', 'job is not a JSON object'),
                ('no id', {k: v for k, v in self.raw_job().items() if k != 'id'}, 'job is missing id'),
                ('no out_dir', {k: v for k, v in self.raw_job().items() if k != 'out_dir'}, 'job is missing out_dir'),
                ('a numeric id', self.raw_job(id=7), 'non-empty string in id')]:
            with self.subTest(label):
                code, stderr = self.run_main(job)
                self.assertEqual(code, 2)
                self.assertIn(message, stderr)
                self.assertFalse((self.area / 'out').exists())
        with patch('sys.stderr') as stderr:
            self.assertEqual(worker.main([str(self.area / 'no-such-job.json')]), 2)
        self.assertIn('no-such-job.json', ''.join(call.args[0] for call in stderr.write.call_args_list))

    def test_an_unexpected_parser_error_ends_failed_and_keeps_the_raw_output(self):
        Path(self.env['STUB_OUT']).write_text(json.dumps(claude_result(usage=5)))
        code, stderr = self.run_main(self.raw_job())
        self.assertEqual(code, 0)
        status = json.loads((self.area / 'out/job-1.status.json').read_text())
        self.assertEqual((status['state'], status['harness'], status['exit']), ('failed', 'claude', None))
        self.assertTrue(status['reason'].startswith('AttributeError: '))
        self.assertIn('"usage": 5', (self.area / 'out/job-1.raw.json').read_text())

    def test_an_unwritable_out_dir_exits_2(self):
        (self.area / 'out').write_text('a file, not a folder')
        code, stderr = self.run_main(self.raw_job())
        self.assertEqual(code, 2)
        self.assertIn('out', stderr)

    def test_a_job_file_gets_defaults_and_treats_null_allow_as_no_rules(self):
        job = self.raw_job(allow=None)
        del job['timeout_s']
        loaded = worker.check_job(job)
        self.assertEqual((loaded['allow'], loaded['timeout_s'], loaded['max_turns']), ([], 600, 12))
        self.assertEqual(flag(self.command(loaded), '--allowedTools'), 'Read,Glob,Grep')

    def test_main_runs_the_job_and_returns_zero_whatever_the_state(self):
        path = self.area / 'job.json'
        path.write_text(json.dumps(self.job()))
        Path(self.env['STUB_OUT']).write_text(json.dumps(claude_result(permission_denials=[{'tool_name': 'Bash'}])))
        with patch.dict(os.environ, self.env), patch('sys.stdout'):
            self.assertEqual(worker.main([str(path)]), 0)
        status = json.loads((self.area / 'out/job-1.status.json').read_text())
        self.assertEqual((status['state'], status['denials']), ('denied', ['Bash']))


class ChildProcesses(Fixture):
    def test_every_child_inherits_the_environment_with_hindsight_hooks_off(self):
        usage = self.area / 'usage.json'
        usage.write_text(json.dumps(USAGE))
        for harness, stdout in [('claude', claude_result()), ('antigravity', agy_result())]:
            with self.subTest(harness=harness):
                self.run_stub(self.job(harness), stdout, STUB_USAGE=str(usage), STUB_MARK='inherited')
                envs = [self.area / 'argv.json.env'] + ([self.area / 'argv.json.usage.env'] if harness == 'antigravity' else [])
                for path in envs:
                    env = json.loads(path.read_text())
                    self.assertEqual((env['HINDSIGHT_DISABLE_HOOKS'], env['STUB_MARK']), ('1', 'inherited'))
        self.assertNotIn('HINDSIGHT_DISABLE_HOOKS', os.environ)

    def test_an_antigravity_brief_over_the_argument_limit_fails_before_any_cli_runs(self):
        usage = self.area / 'usage.json'
        usage.write_text(json.dumps(USAGE))
        (self.area / 'brief.md').write_text('-' * 41)
        with patch.object(worker, 'AGY_BRIEF_LIMIT', 40):
            result = self.run_stub(self.job('antigravity'), agy_result(), STUB_USAGE=str(usage))
            self.assertEqual((result['state'], result['exit']), ('failed', None))
            self.assertIn('brief is 41 bytes, over the 40-byte limit', result['reason'])
            self.assertNotIn('quota_check', result)
            self.assertFalse((self.area / 'argv.json').exists())
            self.assertFalse((self.area / 'argv.json.usage').exists())
            claude = self.run_stub(self.job(), claude_result())
            self.assertEqual(claude['state'], 'done')
            (self.area / 'brief.md').write_text('-' * 40)
            self.assertEqual(self.run_stub(self.job('antigravity'), agy_result(), STUB_USAGE=str(usage))['state'], 'done')
        self.assertEqual(flag(json.loads((self.area / 'argv.json').read_text()), '-p'), '-' * 40)


class Windows(Fixture):
    class NT:
        name = 'nt'

        def __getattr__(self, attribute):
            return getattr(os, attribute)

    def test_a_windows_cli_starts_in_its_own_process_group(self):
        with patch.object(worker, 'os', self.NT()), \
                patch.object(worker.subprocess, 'Popen', side_effect=OSError('stopped by the test')) as popen:
            result = worker.execute(self.job(), ['claude', '-p'], 'the brief', self.area)
        self.assertEqual(result['state'], 'failed')
        kwargs = popen.call_args.kwargs
        self.assertEqual(kwargs['creationflags'], worker.NEW_PROCESS_GROUP)
        self.assertNotIn('start_new_session', kwargs)
        self.assertEqual(kwargs['env']['HINDSIGHT_DISABLE_HOOKS'], '1')

    def test_a_windows_stop_kills_the_tree_with_taskkill_and_falls_back_to_kill(self):
        for label, outcome, falls_back in [('taskkill succeeds', {'return_value': subprocess.CompletedProcess([], 0)}, False),
                                           ('taskkill finds no process', {'return_value': subprocess.CompletedProcess([], 128)}, True),
                                           ('taskkill is missing', {'side_effect': FileNotFoundError('taskkill')}, True),
                                           ('taskkill hangs', {'side_effect': subprocess.TimeoutExpired('taskkill', 30)}, True)]:
            with self.subTest(label):
                process = unittest.mock.Mock(pid=4321)
                with patch.object(worker, 'os', self.NT()), patch.object(worker.subprocess, 'run', **outcome) as run:
                    worker.stop(process)
                self.assertEqual(run.call_args.args[0], ['taskkill', '/T', '/F', '/PID', '4321'])
                self.assertEqual(process.kill.called, falls_back)


class EditCheck(Fixture):
    def test_an_edit_job_that_lists_a_missing_file_fails(self):
        (self.area / 'ws/kept.py').write_text('')
        (self.area / 'outside.py').write_text('')
        listed = ['kept.py', str(self.area / 'ws/kept.py'), 'gone.py', '../outside.py']
        for access in ('edit', 'owner-approved'):
            with self.subTest(access=access):
                result = self.run_stub(self.job(access=access), claude_result(
                    structured_output={'status': 'done', 'summary': 'edited', 'files_changed': listed}))
                self.assertEqual((result['state'], result['exit']), ('failed', 0))
                self.assertEqual(result['reason'], 'files_changed lists paths missing under cwd: gone.py, ../outside.py')
        result = self.run_stub(self.job(access='edit'), claude_result(
            structured_output={'status': 'done', 'summary': 'edited', 'files_changed': 'kept.py'}))
        self.assertEqual((result['state'], result['reason']), ('failed', 'files_changed is not a list'))

    def test_an_edit_job_whose_files_exist_or_a_read_job_stays_done(self):
        (self.area / 'ws/kept.py').write_text('')
        for access, listed in [('edit', ['kept.py']), ('edit', None), ('read', ['gone.py'])]:
            with self.subTest(access=access, listed=listed):
                structured = {'status': 'done', 'summary': 'edited'}
                if listed is not None:
                    structured['files_changed'] = listed
                result = self.run_stub(self.job(access=access), claude_result(structured_output=structured))
                self.assertEqual((result['state'], result['reason']), ('done', 'edited'))

    def test_a_blocked_edit_job_is_not_checked(self):
        result = self.run_stub(self.job(access='edit'), claude_result(
            structured_output={'status': 'blocked', 'summary': 'needs git', 'files_changed': ['gone.py']}))
        self.assertEqual(result['state'], 'blocked')


class StartupTrim(Fixture):
    TRIM = ['--setting-sources', 'project', '--strict-mcp-config', '--mcp-config']

    def argv(self):
        return json.loads((self.area / 'argv.json').read_text())

    def test_a_claude_job_loads_no_user_settings_or_mcp_server_by_default(self):
        self.run_stub(self.job(plugin_dir='/opt/hstack/plugin'), claude_result())
        argv = self.argv()
        start = argv.index('--setting-sources')
        self.assertEqual(argv[start:start + 4], self.TRIM)
        self.assertEqual(json.loads(argv[start + 4]), {'mcpServers': {}})
        self.assertEqual(flag(argv, '--plugin-dir'), '/opt/hstack/plugin')
        self.assertNotIn('--bare', argv)

    def test_trim_claude_false_and_antigravity_jobs_keep_the_full_setup(self):
        for job in (self.job(trim_claude=False), self.job('antigravity', skip_quota_check=True)):
            with self.subTest(harness=job['harness']):
                self.run_stub(job, claude_result() if job['harness'] == 'claude' else agy_result())
                argv = self.argv()
                for name in ('--setting-sources', '--strict-mcp-config', '--mcp-config'):
                    self.assertNotIn(name, argv)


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

    def test_a_known_model_whose_pool_group_is_missing_reads_unreadable_and_names_the_group(self):
        usage = json.loads(json.dumps(USAGE))
        usage['command']['data']['groups'] = usage['command']['data']['groups'][:1]
        usage['command']['data']['groups'][0]['buckets'] = usage['command']['data']['groups'][0]['buckets'][:1]
        usage['command']['data']['groups'][0]['buckets'][0]['remaining_fraction'] = 0
        for model, available, check, reason in [
                ('claude-sonnet-5-5-low', True, 'unreadable', 'agy usage lists no Claude and GPT models group'),
                ('gemini-4-hydrogen-low', False, 'exhausted', 'gemini-weekly at 0%, resets 2026-12-17T03:53:50Z')]:
            with self.subTest(model=model):
                report = worker.check_quota(model, usage)
                self.assertEqual((report['available'], report['check'], report['reason']), (available, check, reason))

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
