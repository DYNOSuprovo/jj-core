"""cargo_test.py <arguments>: `cargo test` with these arguments, and its exit code. Beside a red run on GitHub stands then which tests failed and what they said: whoever
is not signed in there sees no log, only such lines. What a test prints is public anyway; the sweeps that must not say what they find (long-e2e.yml) do not come through here.
"""
import re
import subprocess
import sys

p = subprocess.Popen(['cargo', 'test', *sys.argv[1:]], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
lines = []
for raw in p.stdout:
    sys.stdout.buffer.write(raw)
    sys.stdout.buffer.flush()
    lines.append(raw.decode('utf-8', 'replace').rstrip())
code = p.wait()
if code:
    # "---- name stdout ----", what the test said, up to the next one or to the list of names
    said, now = [], None
    for x in lines:
        if m := re.fullmatch(r'---- (.+) stdout ----', x):
            said.append(now := [m[1]])
        elif x in ('failures:', 'successes:') or x.startswith('test result:'):
            now = None
        elif now is not None:
            now.append(x)
    if not said:  # it did not get so far: a test that does not compile, a program of tests that crashed
        said = [['no test said why', *[x for x in lines if x.startswith('error')][:20]]]
    for name, *rest in said[:9]:  # GitHub shows ten of a step
        if len(rest) > 80:
            rest = [*rest[:20], '...', *rest[-60:]]
        text = '\n'.join([name, *rest]).strip()[:20000]
        print('::error::' + text.replace('%', '%25').replace('\r', '%0D').replace('\n', '%0A'), flush=True)
sys.exit(code)
