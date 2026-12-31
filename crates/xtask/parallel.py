"""Run Cargo's workspace test executables in package directories."""

import json
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor, as_completed


ORDER = ("headless", "tsumugi_host", "tsumugi_agents", "integration",
         "tsumugi_net", "tsumugi_window_egui", "tsumugi_window_shared", "tsumugi_core")


def programs(lines):
    tests = []
    paths = []
    outputs = {}
    for line in lines:
        item = json.loads(line)
        if item["reason"] == "build-script-executed":
            outputs[item["package_id"]] = item["out_dir"]
            for path in item["linked_paths"]:
                kind, _, value = path.partition("=")
                if kind in ("native", "dependency", "crate", "framework", "all"):
                    path = value
                if path not in paths:
                    paths.append(path)
        if (item["reason"] == "compiler-artifact" and item["executable"]
                and item["profile"]["test"]):
            tests.append(item)

    def priority(item):
        name = item["target"]["name"]
        return ORDER.index(name) if name in ORDER else len(ORDER)

    return sorted(tests, key=priority), paths, outputs


def summarize(results):
    passed = failed = ignored = 0
    failures = []
    for name, status, output in results:
        if status:
            failures.append(name)
        for match in re.finditer(
            r"^test result: .*?\. (\d+) passed; (\d+) failed; (\d+) ignored;",
            output, re.MULTILINE
        ):
            p, f, i = map(int, match.groups())
            passed += p
            failed += f
            ignored += i
    return (passed, failed, ignored), failures


def environment(pkg, program, index, linked, outputs):
    env = os.environ.copy()
    for key in ("ZDOTDIR", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME"):
        env[key] = os.path.join(env[key], str(index))

    env.pop("OUT_DIR", None)
    if pkg["id"] in outputs:
        env["OUT_DIR"] = outputs[pkg["id"]]
    manifest = Path(pkg["manifest_path"])
    env["CARGO_MANIFEST_DIR"] = str(manifest.parent)
    env["CARGO_MANIFEST_PATH"] = str(manifest)
    for field in ("name", "version", "description", "homepage", "repository",
                  "license", "license_file", "readme", "rust_version"):
        env["CARGO_PKG_" + field.upper()] = pkg[field] or ""
    env["CARGO_PKG_AUTHORS"] = ":".join(pkg["authors"])
    version, _, pre = pkg["version"].split("+")[0].partition("-")
    for key, value in zip(("MAJOR", "MINOR", "PATCH", "PRE"), [*version.split("."), pre]):
        env["CARGO_PKG_VERSION_" + key] = value

    # cargo run already supplied the toolchain library path to xtask.
    key = {"win32": "PATH", "darwin": "DYLD_FALLBACK_LIBRARY_PATH"}.get(
        sys.platform, "LD_LIBRARY_PATH")
    deps = Path(program["executable"]).parent
    paths = [path for path in linked if deps.parent in Path(path).parents]
    paths.extend([str(deps), str(deps.parent)])
    if env.get(key):
        paths.append(env[key])
    env[key] = os.pathsep.join(paths)
    return env


stopped = threading.Event()


def watch_parent():
    # xtask holds the write end even during wait. EOF also covers SIGKILL.
    os.read(0, 1)
    stopped.set()


def capture(args, name=None, **options):
    if stopped.is_set():
        raise InterruptedError
    # A file, not a pipe: a process a test leaves behind would hold a pipe open.
    with tempfile.TemporaryFile() as told:
        def output():
            told.seek(0)
            return told.read().decode("utf-8", "replace")

        child = subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=told,
                                 start_new_session=os.name == "posix", **options)
        try:
            while not stopped.is_set():
                try:
                    return child.wait(timeout=0.25), output()
                except subprocess.TimeoutExpired:
                    continue
        finally:
            if child.poll() is None:
                try:
                    if os.name == "posix":
                        os.killpg(child.pid, signal.SIGKILL)
                    else:
                        child.kill()
                except ProcessLookupError:
                    pass
                child.wait()
        if name:
            print(f"Stopped {name}\n{output()}", flush=True)
        raise InterruptedError


def run_test(program, env, threads):
    target = program["target"]
    name = f"{target['name']} ({target['kind'][0]})"
    start = time.monotonic()
    try:
        status, output = capture(
            [program["executable"], f"--test-threads={threads}"], name,
            cwd=env["CARGO_MANIFEST_DIR"], env=env, stderr=subprocess.STDOUT)
    except InterruptedError:
        raise
    except OSError as error:
        status, output = 1, str(error)
    return name, status, output, time.monotonic() - start


def main(cores, cargo, *args):
    threading.Thread(target=watch_parent, daemon=True).start()
    for sig in (signal.SIGINT, signal.SIGTERM):
        signal.signal(sig, lambda *_: stopped.set())

    status, build = capture([cargo, *args, "--no-run",
                             "--message-format=json-render-diagnostics"])
    if status:
        return status
    tests, linked, outputs = programs(build.splitlines())
    if not tests:
        sys.exit("Cargo reported no test executables")
    status, metadata = capture([cargo, "metadata", "--format-version=1", "--no-deps"])
    if status:
        return status
    packages = {p["id"]: p for p in json.loads(metadata)["packages"]}

    # Each keeps a thread per core, as under cargo test: the slow tests wait
    # rather than compute.
    workers = min(3, (cores + 1) // 2)
    results = []
    times = []
    start = time.monotonic()
    with ThreadPoolExecutor(max_workers=workers) as pool:
        jobs = []
        for index, test in enumerate(tests):
            pkg = packages[test["package_id"]]
            env = environment(pkg, test, index, linked, outputs)
            jobs.append(pool.submit(run_test, test, env, cores))
        for job in as_completed(jobs):
            name, status, output, elapsed = job.result()
            print(f"Running {name}\n{output}", flush=True)
            results.append((name, status, output))
            times.append((elapsed, name))

    (passed, failed, ignored), failures = summarize(results)
    for elapsed, name in sorted(times, reverse=True):
        print(f"{elapsed:6.2f}s  {name}")
    print(f"{passed + failed + ignored} tests: {passed} passed, {failed} failed, "
          f"{ignored} ignored in {time.monotonic() - start:.2f}s")
    if failures:
        print("Failed programs: " + ", ".join(failures))
    return int(bool(failures))


if __name__ == "__main__":
    try:
        sys.exit(main(int(sys.argv[1]), *sys.argv[2:]))
    except InterruptedError:
        sys.exit(1)
