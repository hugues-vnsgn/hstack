import json
import os
import subprocess
import sys
import tempfile
import unittest
from collections.abc import Mapping
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
NATIVE_EXEC = ROOT / "plugin/skills/hugues-mode/scripts/native_exec.py"
NATIVE = ROOT / "tests/fixtures/native-execution"

type Request = dict[str, Any]
type Result = dict[str, Any]

# macOS inspects every new executable the first time it runs, about 85 ms each. Each fake tool is
# therefore a symlink to this one launcher, which runs the body stored beside the symlink.
_SHARED = tempfile.TemporaryDirectory(prefix="native-tools-")
_LAUNCHER = Path(_SHARED.name) / "launcher"
_LAUNCHER.write_text(f"#!{sys.executable}\nimport sys\nexec(open(sys.argv[0] + '.body').read())\n")
_LAUNCHER.chmod(0o755)

XCODE_SUMMARY: Mapping[str, object] = {
    "title": "Test - My App",
    "result": "Passed",
    "passedTests": 2,
    "failedTests": 0,
    "skippedTests": 1,
    "expectedFailures": 0,
    "totalTestCount": 3,
    "devicesAndConfigurations": [{"device": {"deviceId": "OWNED-SIM"}}],
    "testFailures": [],
}


class NativeExecutionFixture(unittest.TestCase):
    def setUp(self) -> None:
        temp = tempfile.TemporaryDirectory(prefix="native helper ")
        self.addCleanup(temp.cleanup)
        self.area = Path(temp.name).resolve()
        self.consumer = self.area / "consumer with spaces"
        self.consumer.mkdir()
        self.store = self.area / "retained evidence"
        self.bin = self.area / "tools"
        self.bin.mkdir()

    def tool(self, name: str, body: str) -> str:
        path = (self.consumer if name == "gradlew" else self.bin) / name
        path.with_name(name + ".body").write_text(body)
        if not path.is_symlink():
            path.symlink_to(_LAUNCHER)
        return str(path)

    def request(self, tool: str = "swiftpm", body: str = "", operation: str = "test") -> Request:
        names = {"swiftpm": "swift", "xcodebuild": "xcodebuild", "gradle": "gradlew"}
        reports = {
            "swiftpm": "result.xml",
            "xcodebuild": "result.xcresult",
            "gradle": "app/build/test-results/testDebugUnitTest",
        }
        executable = self.tool(names[tool], body)
        report = self.consumer / reports[tool]
        target: dict[str, str]
        if tool == "swiftpm":
            argv = [executable, operation, "--disable-swift-testing"]
            target = {"package": str(self.consumer)}
            if operation == "test":
                argv += ["--xunit-output", str(report)]
        elif tool == "xcodebuild":
            argv = [executable, operation, "-project", "My App.xcodeproj", "-scheme", "My App"]
            argv += ["-destination", "id=OWNED-SIM"]
            target = {"scheme": "My App", "destination": "id=OWNED-SIM"}
            if operation == "test":
                argv += ["-resultBundlePath", str(report)]
        else:
            task = ":app:testDebugUnitTest" if operation == "test" else ":app:assembleDebug"
            argv = [executable, task]
            target = {"task": task, "report_dir": str(report)}
        return {
            "argv": argv,
            "cwd": str(self.consumer),
            "operation": operation,
            "target": target,
            "reports": [str(report)] if operation == "test" else [],
            "env": {"PATH": str(self.bin) + os.pathsep + os.environ["PATH"]},
            "timeout_seconds": 10,
        }

    def helper_argv(self, tool: str, request: Request) -> list[str]:
        path = self.area / "request.json"
        path.write_text(json.dumps(request))
        argv = [sys.executable, str(NATIVE_EXEC), tool, "--request", str(path)]
        return [*argv, "--store", str(self.store)]

    def result(
        self, tool: str, request: Request, exit_code: int = 0, timeout: float = 20
    ) -> tuple[Result, Path]:
        process = subprocess.run(
            self.helper_argv(tool, request),
            cwd=self.consumer,
            capture_output=True,
            timeout=timeout,
        )
        self.assertEqual(process.returncode, exit_code, process.stderr.decode(errors="replace"))
        self.assertLessEqual(len(process.stdout), 8192)
        value: Result = json.loads(process.stdout)
        attempt = Path(value["attempt"])
        self.assertEqual(json.loads((attempt / "summary.json").read_text()), value)
        return value, attempt

    @staticmethod
    def xml(tests: int = 1, failed: bool = False, skipped: bool = False) -> str:
        marks = [""] * tests
        if skipped:
            marks[-1] = "<skipped />"
        if failed:
            marks[0] = '<failure message="expected greeting" />'
        cases = "".join(
            f'<testcase classname="AppTests" name="test{i}">{mark}</testcase>'
            for i, mark in enumerate(marks)
        )
        return (
            f'<testsuite name="AppTests" tests="{tests}" failures="{int(failed)}" errors="0" '
            f'skipped="{int(skipped)}">{cases}</testsuite>'
        )

    def xml_child(self, xml: str, tool: str = "swiftpm") -> str:
        gradle = tool == "gradle"
        folder = "app/build/test-results/testDebugUnitTest/TEST-App.xml"
        body = f"from pathlib import Path\np = Path({folder if gradle else 'result.xml'!r})\n"
        body += f"p.parent.mkdir(parents=True, exist_ok=True)\np.write_text({xml!r})\n"
        return body + ("print('> Task :app:testDebugUnitTest')\n" if gradle else "")

    def inspector(self, **changes: object) -> None:
        """Install an `xcrun` that prints a test summary and records how it was called."""
        self.tool(
            "xcrun",
            "import json,os,sys\nfrom pathlib import Path\n"
            "seen = {'argv': sys.argv, 'cwd': os.getcwd()}\n"
            "Path('inspector-observed.json').write_text(json.dumps(seen))\n"
            f"print(json.dumps({ ({**XCODE_SUMMARY, **changes})!r}))\n",
        )

    def xcode(self, device: str = "OWNED-SIM", failed: int = 0) -> Request:
        failure = {"testName": "testGreeting()", "failureText": "Expected greeting"}
        self.inspector(
            result="Failed" if failed else "Passed",
            passedTests=2 - failed,
            failedTests=failed,
            devicesAndConfigurations=[{"device": {"deviceId": device}}],
            testFailures=[failure] if failed else [],
        )
        return self.request(
            "xcodebuild",
            "from pathlib import Path\nPath('result.xcresult').mkdir()\n"
            "Path('result.xcresult/Data').write_bytes(b'native bundle')\n",
        )

    def captured_child(
        self, name: str, report: bool = True, log: str = "stdout", tool: str = "swiftpm"
    ) -> str:
        body = self.xml_child((NATIVE / f"{name}.xml").read_text(), tool) if report else ""
        path = NATIVE / f"{name}.{log}.txt"
        if path.exists():
            body += f"import sys\nsys.{log}.buffer.write({path.read_bytes()!r})\n"
        return body

    def instrument_request(self, output: str) -> Request:
        runner = "org.u3.drafts.test/androidx.test.runner.AndroidJUnitRunner"
        executable = self.tool("adb", f"print({output!r})\n")
        shell = ["shell", "am", "instrument", "-w", "-r", runner]
        return {
            "argv": [executable, "-s", "emulator-5560", *shell],
            "cwd": str(self.consumer),
            "operation": "test",
            "target": {"serial": "emulator-5560", "runner": runner},
            "reports": [],
            "env": {},
            "timeout_seconds": 10,
        }

    def fake_git(self, status_body: str) -> None:
        self.tool(
            "git",
            "import json,sys\nfrom pathlib import Path\n"
            "if sys.argv[1:] == ['rev-parse', 'HEAD']:\n    print('" + "a" * 40 + "')\n"
            "else:\n    Path('git-status-argv.json').write_text(json.dumps(sys.argv[1:]))\n"
            + status_body,
        )
