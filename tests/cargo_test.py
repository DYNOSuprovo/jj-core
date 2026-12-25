"""cargo_test.py <arguments>: `cargo test` with these arguments, and its exit code. Beside a red run on GitHub stands then which tests failed and what they said: whoever
is not signed in there sees no log, only such lines. What a test prints is public anyway; the sweeps that must not say what they find (long-e2e.yml) do not come through here.
"""
import os
import re
import subprocess
import sys
import threading


def beside_the_run(text, most=4000):
    """GitHub keeps the first 4096 characters. The beginning says what failed, the end what the nodes wrote: both stay"""
    text = text.strip()
    if len(text) > most:
        text = text[:1500] + '\n[...]\n' + text[-(most - 1510):]
    print('::error::' + text.replace('%', '%25').replace('\r', '%0D').replace('\n', '%0A'), flush=True)


p = subprocess.Popen(['cargo', 'test', *sys.argv[1:]], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
lines = []


def read():
    for raw in p.stdout:
        sys.stdout.buffer.write(raw)
        sys.stdout.buffer.flush()
        lines.append(raw.decode('utf-8', 'replace').rstrip())


# cargo's end counts, not that of its output: a program that a failed test left behind can hold the output open for as long as it runs
reader = threading.Thread(target=read, daemon=True)
reader.start()
code = p.wait()
reader.join(10)
if code:
    # "---- name stdout ----", what the test said, up to the next one or to the list of names
    all_, said, now = list(lines), [], None
    for x in all_:
        if m := re.fullmatch(r'---- (.+) stdout ----', x):
            said.append(now := [m[1]])
        elif x in ('failures:', 'successes:') or x.startswith('test result:'):
            now = None
        elif now is not None:
            now.append(x)
    for one in said[:8]:  # GitHub shows ten of a step
        beside_the_run('\n'.join(one))
    # what cargo itself says: a test that does not compile, or a program of tests that crashed, with its exit code. That one names no test
    at = [i for i, x in enumerate(all_) if re.match(r'error(\[\w+\])?:', x)]
    near = sorted({j for i in at for j in range(i, min(i + 6, len(all_)))})
    beside_the_run('\n'.join([f'cargo test ended with {code}; {len(said)} tests said why', *(all_[j] for j in near)]))
sys.stdout.flush()
os._exit(code if 0 <= code < 256 else 1)  # not sys.exit: the reader may still wait
