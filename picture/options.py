"""options.py <jj.exe or jjnet.exe>: shows that the user's program has none of the trial paths.

Every option in jj.cpp is read; all but the allowed ones must not stand in the program as text, and must end it with code 2.
"""
import pathlib
import re
import subprocess
import sys

ALLOWED = {'--demo', '--ag', '--izle-adres'}
exe = pathlib.Path(sys.argv[1]).resolve()
begin = [str(exe)] + (['picture'] if 'jjnet' in exe.name else [])
source = pathlib.Path(__file__).with_name('jj.cpp').read_text(encoding='utf-8')
options = set(re.findall(r'k == L"(--[a-z0-9-]+)"', source)) | set(re.findall(r'a\[i\], L"(--[a-z0-9-]+)"', source))
forbidden = sorted(options - ALLOWED)
assert ALLOWED <= options and '--onay-dene' in forbidden and '--takas-dene' in forbidden and len(forbidden) > 30, 'the options could not be read'
data, bad = exe.read_bytes(), []
standing = [option for option in forbidden if (option + '\0').encode('utf-16-le') in data]
if standing:  # a check build: it is not started, its options would do something
    sys.exit(f'{len(standing)} trial options stand in the program: {standing}')
for option in forbidden:
    for args in ([option, '1'], [option], ['--ag', '7951', option, '1']):
        try:
            code = subprocess.run([*begin, *args], timeout=20).returncode
        except subprocess.TimeoutExpired:
            code = 'opened'
        if code != 2:
            bad.append(f'{args}: {code}')
print(f'{len(forbidden)} options tried:', 'all refused' if not bad else bad)
sys.exit(bool(bad))
