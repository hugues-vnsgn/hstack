from pathlib import Path
import re
import sys
import unittest

from test_host_adapters import InstalledFixture

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
import check_core

SKILL = ROOT / 'plugin/skills/sql-best-practices'
ENGINES = ['postgres.md', 'mysql.md', 'sqlserver.md', 'sqlite.md']


def links(text):
    return re.findall(r'\]\(([^)#]+)(?:#[^)]*)?\)', text)


class InstalledSqlGuidance(InstalledFixture, unittest.TestCase):
    def read(self, path):
        result = self.bound('read-workflow', path)
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout

    def test_host_contract_routes_sql_files_and_table_plans_to_the_body(self):
        host = self.read('adapters/host.md')
        self.assertIn('| SQL, migration or schema files, app queries, or planning table changes | [SQL scope](host-sql.md) |', host)
        scope = ' '.join(self.read('adapters/host-sql.md').split())
        self.assertIn('Read `../skills/sql-best-practices/SKILL.md` in full', scope)
        for moment in ['a `.sql` file, a migration, or a schema file',
                       'writing or changing a query in application code',
                       'adds or changes tables, columns, indexes or constraints, before any SQL file exists']:
            self.assertIn(moment, scope)
        self.assertIn('This read grants no database access.', scope)


class SqlGuidanceSource(unittest.TestCase):
    def setUp(self):
        self.body = (SKILL / 'SKILL.md').read_text()

    def test_skill_is_user_only_on_every_host(self):
        fields = check_core.native_frontmatter(self.body)
        self.assertIs(fields['disable-model-invocation'], True)
        self.assertEqual(fields['paths'], check_core.AUTHORED_SKILLS['sql-best-practices']['paths'])
        self.assertIn('sql-best-practices', check_core.USER_ONLY)
        self.assertEqual((SKILL / 'agents/openai.yaml').read_text(),
                         'policy:\n  allow_implicit_invocation: false\n')

    def test_body_stays_a_short_gate_list(self):
        self.assertLessEqual(len(self.body.splitlines()), 80)
        text = ' '.join(self.body.split())
        self.assertIn('Never run schema or data changes against a shared, staging or production database.', text)
        for gate in ['Migrations go up, down and up again in a throwaway database of the same engine',
                     '`EXPLAIN (ANALYZE, BUFFERS)`', 'SQLite never stands in for another engine.',
                     '`uvx --from squawk-cli squawk <file>`', '`uvx sqlfluff lint --dialect <engine> <file>`',
                     'Write a Mermaid `erDiagram`.', 'expand, migrate, contract',
                     'First insert a representative row in each table the migration touches',
                     'Writing a query, a migration or a write path: read [patterns](references/patterns.md).']:
            self.assertIn(gate, text)

    def test_every_reference_is_linked_from_the_body_and_resolves(self):
        linked = {Path(link).name for link in links(self.body) if link.startswith('references/')}
        shipped = {p.name for p in (SKILL / 'references').glob('*.md')}
        self.assertEqual(linked, shipped)
        self.assertEqual(shipped, set(ENGINES) | {'orms.md', 'patterns.md'})
        for link in links(self.body):
            if not link.startswith('http'):
                self.assertTrue((SKILL / link).resolve().is_file(), link)

    def test_each_engine_reference_names_its_plan_tool_and_throwaway_database(self):
        for name, plan in [('postgres.md', 'EXPLAIN (ANALYZE, BUFFERS)'), ('mysql.md', 'EXPLAIN ANALYZE'),
                           ('sqlserver.md', 'SET STATISTICS IO, TIME ON'), ('sqlite.md', 'EXPLAIN QUERY PLAN')]:
            text = (SKILL / 'references' / name).read_text()
            self.assertIn(plan, text, name)
            self.assertIn('Throwaway database' if name != 'sqlite.md' else 'throwaway database', text, name)
        sqlite = ' '.join((SKILL / 'references/sqlite.md').read_text().split())
        self.assertIn('Run `PRAGMA legacy_alter_table = OFF` first.', sqlite)


if __name__ == '__main__':
    unittest.main()
