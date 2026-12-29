"""How fast a cage starts, and what is left when hStack dies while it starts. Trial L0.

    timing.py cost              median of 20 starts of /usr/bin/true
    timing.py kill [starts]     kills the parent 0 to 30 ms after it began to start a cage
    timing.py ps                what `ps` shows outside for a running cage
"""
import collections
import os
import random
import signal
import statistics
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cage  # noqa: E402

PYTHON = os.path.realpath(sys.executable)
ENV = {"PATH": "/usr/bin:/bin"}


def check_spec(root):
    folders = {name: f"{root}/{name}" for name in ("checkout", "tmp", "home")}
    for folder in folders.values():
        os.makedirs(folder, exist_ok=True)
    return {"kind": "check", "user_home": os.path.expanduser("~"),
            "read": [os.path.dirname(os.path.abspath(__file__))], **folders}


def worker_spec(root):
    folders = {name: f"{root}/{name}" for name in ("workspace", "tmp", "home")}
    for folder in (*folders.values(), folders["workspace"] + "/.git"):
        os.makedirs(folder, exist_ok=True)
    return {"kind": "worker", "write": True, "programs": ["/usr/bin/true"], **folders}


def cost(root):
    specs = {"no cage": None, "check": check_spec(root + "/c"), "worker": worker_spec(root + "/w")}
    for name, spec in specs.items():
        times = []
        for _ in range(21):
            begin = time.perf_counter()
            if spec:
                code = cage.start(spec, ["/usr/bin/true"], ENV, is_bare=True).wait()
            else:
                code = subprocess.Popen(["/usr/bin/true"], env=ENV, start_new_session=True).wait()
            times.append((time.perf_counter() - begin) * 1000)
            assert code == 0
        times = times[1:]  # the first one fills the caches
        print(f"{name}: median {statistics.median(times):.1f} ms, "
              f"{min(times):.1f} to {max(times):.1f}")


def parent(root, mark, guard, is_bare):
    """Stands in for hStack: starts a cage and waits. Says when it begins."""
    spec = check_spec(root)
    print("now", flush=True)
    cage.start(spec, ["sleep", mark], ENV, guard=guard, is_bare=is_bare,
               stdout=subprocess.DEVNULL).wait()


def kill(root, starts):
    ways = {"--die-with-parent": (False, True),
            "and a death signal set before exec": (True, True),
            "and process 1 that watches a pipe": (True, False)}
    for name, (guard, is_bare) in ways.items():
        left = collections.Counter()
        delays = []
        for batch in range(starts // 20):
            marks = {}
            for number in range(20):
                mark, delay = f"7.{batch:03}{number:03}", random.uniform(0, 0.03)
                process = subprocess.Popen(
                    [PYTHON, __file__, "parent", f"{root}/{mark}", mark, str(int(guard)),
                     str(int(is_bare))], stdout=subprocess.PIPE)
                process.stdout.readline()
                time.sleep(delay)
                process.send_signal(signal.SIGKILL)
                process.wait()
                process.stdout.close()
                marks[mark] = delay
            time.sleep(0.5)
            shown = subprocess.check_output(["ps", "-A", "-o", "pid=,args="], text=True)
            for mark, delay in marks.items():
                lines = [line.split(None, 1) for line in shown.splitlines() if mark in line]
                if not lines:
                    continue
                runs = any(line[1] == "sleep " + mark for line in lines)
                left["program runs on" if runs else "only a stuck bwrap"] += 1
                delays.append(round(delay * 1000, 1))
                for pid, _ in lines:  # all of them were started here and carry this mark
                    try:
                        os.kill(int(pid), signal.SIGKILL)
                    except ProcessLookupError:
                        pass
        print(f"{name}: {dict(left) or 'nothing left'} of {starts // 20 * 20} starts"
              + (f", killed after {min(delays)} to {max(delays)} ms" if delays else ""), flush=True)


def ps(root):
    for name, spec in (("check", check_spec(root + "/c")), ("worker", worker_spec(root + "/w"))):
        spec.setdefault("programs", []).append("/usr/bin/sleep")
        process = cage.start(spec, ["/usr/bin/sleep", "3"], ENV, is_bare=True)
        time.sleep(0.5)
        shown = subprocess.check_output(["ps", "-A", "-o", "pgid=,stat=,pid=,etime=,comm="], text=True)
        print(f"{name}, started as {process.pid}:")
        print("\n".join(line for line in shown.splitlines() if line.split()[0] == str(process.pid)))
        os.killpg(process.pid, signal.SIGKILL)
        process.wait()


if __name__ == "__main__":
    if sys.argv[1] == "parent":
        parent(sys.argv[2], sys.argv[3], sys.argv[4] == "1", sys.argv[5] == "1")
    else:
        with tempfile.TemporaryDirectory(prefix="hstack-trial-", dir=os.path.expanduser("~")) as root:
            if sys.argv[1] == "kill":
                kill(root, int(sys.argv[2]) if len(sys.argv) > 2 else 400)
            else:
                {"cost": cost, "ps": ps}[sys.argv[1]](root)
