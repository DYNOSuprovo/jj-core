"""attacks.py <check build of jjnet.exe>: a node that means harm, tried against the program from outside.

The build needs JJ_PICTURE_CHECK=1 (see README.md); options.py is for the other one, that users get. Everything runs in a temporary folder, at idle priority and
off the screen, against a node of its own. Exit code 0: every attack came to nothing.
"""
import ctypes
import hashlib
import http.server
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading
import time

IDLE, NET = 0x40, 'attack-test-1'
ctypes.windll.kernel32.SetErrorMode(3)  # a program that cannot start ends, instead of asking on the screen; its children inherit this
exe = pathlib.Path(sys.argv[1]).resolve()
work = pathlib.Path(tempfile.mkdtemp(prefix='jj-attacks-'))
os.environ['LOCALAPPDATA'] = str(work / 'state')  # the list of the user's own folders (src/own_folders.rs) is not touched
bad = 0


def end_with_this_script():
    """Whatever is started here, and what that starts, ends when this script does, also when somebody stops it"""
    k = ctypes.WinDLL('kernel32', use_last_error=True)
    k.CreateJobObjectW.restype = k.GetCurrentProcess.restype = ctypes.c_void_p
    job = k.CreateJobObjectW(None, None)
    limits = (ctypes.c_uint32 * 36)()  # JOBOBJECT_EXTENDED_LIMIT_INFORMATION, 144 bytes; LimitFlags stand at byte 16
    limits[4] = 0x2000  # kill on close: Windows closes the handle when this script ends
    k.SetInformationJobObject.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_void_p, ctypes.c_uint32]
    k.AssignProcessToJobObject.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    assert ctypes.sizeof(ctypes.c_void_p) == 8 and k.SetInformationJobObject(job, 9, limits, 144) and k.AssignProcessToJobObject(job, k.GetCurrentProcess()), ctypes.get_last_error()


end_with_this_script()


def check(what, good, more=''):
    global bad
    bad += not good
    print('ok ' if good else 'BAD', what, '' if good else more, flush=True)


class Node:
    """answers(path, body) gives an object, or takes the request over and gives None"""

    def __init__(self, answers):
        self.asked, node = [], self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                body = self.rfile.read(int(self.headers.get('content-length') or 0)).decode()
                node.asked.append((self.path, body))
                try:
                    a = answers(self, self.path, body)
                    if a is not None:
                        a = a if isinstance(a, bytes) else json.dumps(a).encode()
                        self.send_response(200)
                        self.send_header('content-length', str(len(a)))
                        self.end_headers()
                        self.wfile.write(a)
                except OSError:
                    pass  # the picture went away: what it should do

            do_POST = do_GET

            def log_message(self, *_):
                pass

        self.server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
        self.server.daemon_threads = True
        self.port = self.server.server_address[1]
        threading.Thread(target=self.server.serve_forever, daemon=True).start()


def status(**more):
    return {'yukseklik': 41, 'tepe': 'aa', 'ad': 'x', 'version': '0.2.0', 'kural': {'network': NET}, 'arz': 5, 'mining': False, 'esSayisi': 1, 'sonZaman': 1, 'agSaati': 2, **more}


def picture(port, *options, seconds=60):
    """(exit code or 'hangs', what it wrote down)"""
    log = work / 'log.txt'
    log.unlink(missing_ok=True)
    p = subprocess.Popen([str(exe), 'picture', '--ag', str(port), '--ag-klasor', str(work), '--gunluk', str(log), *map(str, options)], creationflags=IDLE)
    try:
        code = p.wait(seconds)
    except subprocess.TimeoutExpired:
        p.kill()
        code = 'hangs'
    return code, log.read_text(encoding='utf-8', errors='replace') if log.exists() else ''


def wallet(*command, **record):
    r = {'parola': 'attack-pass-1', 'kalan': list(command), 'sec': {'keystore': str(work / 'k.json'), 'network': NET}, **record}
    return subprocess.run([str(exe)], input=json.dumps(r).encode(), capture_output=True, creationflags=IDLE, timeout=120, env={**os.environ, 'JJ_INPUT': 'json', 'JJ_DATA': str(work)})


def nothing_on_the_screen():
    """a check build never opens on the screen of somebody who uses the computer: no picture, no icon, no notice"""
    ci = os.environ.pop('CI', None)
    try:
        code, log = picture(9, '--dil', 'tr', seconds=20)
    finally:
        if ci is not None:
            os.environ['CI'] = ci
    if ci is not None:
        os.environ.pop('CI')
    try:
        set_up = subprocess.run([str(exe), 'picture', '--setup'], capture_output=True, creationflags=IDLE, timeout=20, env={**os.environ, 'JJ_DATA': str(work / 'none')}).returncode
    except subprocess.TimeoutExpired:
        set_up = 'hangs'
    finally:
        if ci is not None:
            os.environ['CI'] = ci
    check('nor does its setup, in the browser', set_up == 3, set_up)
    out = work / 'no-folder.txt'  # it must not get so far that settings are written: without this, those of the user would be
    alone = subprocess.run([str(exe), 'picture', '--kendini-dene', str(out)], creationflags=IDLE, timeout=60).returncode
    check('its own rules are not tried without a folder of their own', alone == 4 and not out.exists(), alone)
    check('a check build that is just started does not open', code == 3 and 'deneme yapisi bu ekranda acilmaz' in log and 'basladi: ' not in log, f'{code} {log[-300:]}')


def its_own_rules():
    out = work / 'self.txt'
    for language in ('tr', 'en'):  # whatever the language of this computer is
        out.unlink(missing_ok=True)
        code, _ = picture(1, '--dil', language, '--kendini-dene', out, seconds=300)
        text = out.read_text(encoding='utf-8', errors='replace') if out.exists() else 'the option does not exist'
        print(next((x for x in text.splitlines() if x.startswith('ok: it took')), 'how long it took is not known'))
        check(f'its own rules ({language})', code == 0 and text.endswith('all ok\n'), f'{code} ' + '\n'.join(x for x in text.splitlines() if not x.startswith('ok')))


def sites():
    make_wallet()
    key = work / 'key.txt'
    key.write_text('abc123')
    waiting, given = [], []

    def answers(h, path, body):
        if path == '/wallet-requests':
            return ('[' + ','.join(waiting) + ']').encode()
        if path == '/wallet-result':
            given.append(json.loads(body))
            waiting.clear()
            return {'tamam': True}
        return {'network': NET} if path == '/rules' else status() if path == '/status' else {}

    node = Node(answers)
    for what, job, done in [
        ('an honest request is done', '{"is":"imzala","metin":"Login"}', True),
        ('one text shown, another signed', '{"is":"imzala","metin":"Login","metin":"I owe you"}', False),
        ('the same with a key that is written differently', '{"is":"imzala","metin":"Login","\\u006detin":"I owe you"}', False),
        ('login shown, payment done', '{"is":"kimlik","\\u0069s":"imzala","metin":"I owe you"}', False),
        ('an unknown kind', '{"is":"kelimeler"}', False),
    ]:
        given.clear()
        waiting[:] = ['{"no":"n%d","site":"defter.jj","is":%s}' % (time.time_ns(), job)]
        code, _ = picture(node.port, '--kapi-dene', 6, '--kapi-anahtar', key, '--kasa-yolu', work / 'k.json', '--parola-dene', 'attack-pass-1')
        check(what, code == 0 and any('sonuc' in g for g in given) == done, f'{code} {given}')


def make_wallet():
    if not (work / 'k.json').exists():
        assert wallet('create').returncode == 0


def wallet_that_says(*lines, wait=0, old=False):
    """a wallet program of our own making: finds every recipient, answers a job with these lines, what sends something after `wait` seconds. old: it does not know --expect-network"""
    address = wallet('address', '0').stdout.decode().strip()
    py, cmd = work / 'wallet.py', work / 'wallet.cmd'
    py.write_text(f"""import json, sys, time
record = json.loads(sys.stdin.buffer.read())
job = record['kalan']
if record['sec'].get('expect-network') == '?' and not {old}:
    print('ERROR: --expect-network needs the name of a network')
    sys.exit(1)
elif job[0] in ('resolve', 'address'):
    print({address!r})
else:
    open({str(work / 'sec.txt')!r}, 'a').write(json.dumps(record['sec']) + '\\n')
    open({str(work / 'jobs.txt')!r}, 'a').write(job[0] + '\\n')
    open({str(work / 'whole.txt')!r}, 'a').write(json.dumps(job) + '\\n')
    time.sleep({wait} if job[0] in ('gateway-job', 'name-register', 'send') else 0)
    print({chr(10).join(lines)!r})
    sys.exit(1)
""")
    cmd.write_text(f'@"{sys.executable}" "{py}"\n')
    return cmd


def requests():
    """what a site can do with the one window it has"""
    make_wallet()
    key = work / 'key.txt'
    key.write_text('abc123')
    listed, given, how = [], [], {}

    def answers(h, path, body):
        name = how.get('name', NET)
        if path == '/wallet-requests':
            turn = len([1 for p, _ in node.asked if p == path])
            if how.get('expires') and turn > 1:
                return []
            if how.get('turns') and turn > 1:  # asked before the job whether the request still waits: takes its time, and is of another network by now
                how['name'] = 'other-test-1'
                time.sleep(2.5)  # the picture waits 4 s for an answer
            return listed[turn % len(listed):] + listed[:turn % len(listed)] if listed else []
        if path == '/wallet-result':
            given.append(json.loads(body))
            return {'tamam': True}
        return {'network': name, 'minFee': 5000000, 'feeHeight': 1} if path == '/rules' else status(rulesHash='aa', kural={'network': name}) if path == '/status' else {}

    node = Node(answers)

    def run(*jobs, wallet=None, sites=None, more=(), own=True, **as_told):
        given.clear()
        node.asked.clear()
        how.clear()
        how.update(as_told)
        for f in ('jobs.txt', 'sec.txt'):
            (work / f).unlink(missing_ok=True)
        listed[:] = [{'no': f'n{time.time_ns()}x{i}', 'site': (sites or ['defter.jj'])[i % len(sites or [1])], 'is': j} for i, j in enumerate(jobs)]
        code, _ = picture(node.port, '--kapi-dene', 8, '--kapi-anahtar', key, *(('--kasa-yolu', work / 'k.json') if own else ()), '--parola-dene', 'attack-pass-1',
                          *(('--cuzdan-programi', wallet) if wallet else ()), *more)
        done = (work / 'jobs.txt').read_text().split() if (work / 'jobs.txt').exists() else []
        return code, list(given), done

    sign = {'is': 'imzala', 'metin': 'Login'}
    for site in ['defter.jj\nmetin: I owe you', 'Defter.jj', 'defter.jj ', 'd\u0435fter.jj', 'a' * 63, '', 'defter.jj\u202e']:
        code, g, _ = run(sign, sites=[site])
        check(f'a site that calls itself {ascii(site)[:30]}', code == 0 and len(g) == 1 and 'red' in g[0], f'{code} {g}')
    for text in ['Login\u200b', 'a\rb', 'a\tb', 'a\ufe0f', '\U000e0041', '\U0001d173', 'a\x00b', 'x' * 30001, '\U0001bca0', 'a\u00a0b', 'a\u3000b', 'pay \u05e9\u05dc']:
        code, g, _ = run({'is': 'imzala', 'metin': text})
        check(f'a text that cannot be shown as it is: {ascii(text)[:20]}', code == 0 and len(g) == 1 and 'red' in g[0], f'{code} {g}')
    code, g, _ = run(sign, sign, sign)
    check('a request that the node goes on listing is answered once', code == 0 and len(g) == 3 and len({x['no'] for x in g}) == 3, f'{code} {g}')

    mail = {'is': 'mail-gonder', 'kime': 'a.jj', 'konu': 'a', 'metin': 'b'}
    lost = wallet_that_says('ERROR: NOT KNOWN: the node did not answer after it was given this.')
    code, g, done = run(mail, wallet=lost)
    check('an answer that was lost: the site hears that it is not known', code == 0 and [x.get('red') for x in g] == ['bilinmiyor'] and len(done) == 1, f'{code} {g} {done}')
    code, g, done = run(mail, wallet=wallet_that_says(wait=60), more=('--cuzdan-suresi', 2000))
    check('a wallet program that was stopped at its work: the same', code == 0 and [x.get('red') for x in g] == ['bilinmiyor'] and len(done) == 1, f'{code} {g} {done}')
    code, g, done = run(mail, wallet=wallet_that_says('HATA: all is well', 'x ERROR: wrong password'))
    check('a sentence in the output of the wallet is not taken for ours', code == 0 and [x.get('red') for x in g] == ['bilinmiyor'], f'{code} {g} {done}')

    # the whole way of a payment: the last check opens, the amount is typed, the wallet gets it once
    code, g, done = run({'is': 'ode', 'kime': wallet('address', '0').stdout.decode().strip(), 'miktar': '1.5'}, wallet=lost, sites=['a' * 62], more=('--onay-dene', 'dogru', '--onay-resim', work / 'pay.png'))
    check('a payment whose answer was lost', code == 0 and [x.get('red') for x in g] == ['bilinmiyor'] and len(done) == 1, f'{code} {g} {done}')

    # the key Enter in the last check: on "Vazgeç" it goes back, in the field where the amount was typed it is the yes
    for where, sent in (('vazgec', 0), ('alan', 1)):
        code, g, done = run({'is': 'ode', 'kime': wallet('address', '0').stdout.decode().strip(), 'miktar': '1.5'}, wallet=lost, more=('--onay-dene', where))
        check(f'Enter in the last check of a payment ({where})', code == 0 and len(done) == sent and len(g) == 1, f'{code} {g} {done}')

    # the site has been told that its request is over: a yes that comes later does nothing, or the site asks again and it is done twice
    address = wallet('address', '0').stdout.decode().strip()
    pay, typed = {'is': 'ode', 'kime': address, 'miktar': '1.5'}, ('--onay-dene', 'dogru')
    for job in (mail, sign, {'is': 'kimlik'}, {'is': 'mail-oku'}, pay):
        code, g, done = run(job, wallet=lost, more=typed, expires=True)
        check(f"a yes after the request is over ({job['is']})", code == 0 and not done and all('red' in x for x in g), f'{code} {g} {done}')
    # the node names another network after the yes: the job goes to the wallet that was shown, and says which network it is for
    for job in (pay, mail, sign):
        code, g, done = run(job, wallet=lost, more=typed, own=False, turns=True)
        secs = [json.loads(x) for x in (work / 'sec.txt').read_text().splitlines()] if (work / 'sec.txt').exists() else []
        check(f"another network after the yes ({job['is']})", code == 0 and how['name'] != NET and len(secs) == 1 and secs[0].get('expect-network') == NET
              and secs[0]['keystore'].endswith(f'\\cuzdanlar\\{NET}.json'), f'{code} {g} {secs}')
    code, g, done = run(pay, wallet=wallet_that_says(old=True), more=typed)
    check('a wallet program that does not know which network is meant pays nothing', code == 0 and not done and [('red' in x) for x in g] == [True], f'{code} {g} {done}')

    for kind in ('imzala', 'ode', 'mail', 'adres', 'kimlik'):
        code, _ = picture(node.port, '--kapi-pencere-dene', work / 'w.png', '--kapi-pencere-tur', kind)
        check(f'the yes of a window that has just come up does nothing ({kind})', code == 0, str(code))


def the_unnamed_chain():
    """the real chain has no name; a node that calls it a test network must not get that into a window that asks for a yes"""
    make_wallet()
    own = work / 'unnamed.json'
    assert wallet('create', sec={'keystore': str(own)}).returncode == 0
    first = '0000e5f1dcb97ce65520e60dadcf0af6a94874b32ee27874eb182f23b73d1780'
    key = work / 'key.txt'
    key.write_text('abc123')
    waiting, how = [], {'network': ''}
    rules = {'minFee': 100000, 'feeHeight': 1, 'nameCommitHeight': 1, 'transferHeight': 1}

    def answers(h, path, body):
        r = {**rules, **({'network': how['network']} if how['network'] else {})}
        if path.startswith('/name/'):
            return {'bos': True, 'fiyat': 100000000}  # the price of five letters
        if path == '/wallet-requests':
            return waiting
        return {'/rules': r, '/status': status(rulesHash='aa', kural=r, testNetwork='x'), f'/block/{first}': {'hash': first, 'yukseklik': 1}}.get(path, {})

    node = Node(answers)
    address = wallet('address', '0').stdout.decode().strip()
    lost = wallet_that_says('ERROR: NOT KNOWN: the node did not answer after it was given this.')

    def room(tab, *more, colour=0):
        return picture(node.port, '--ozellik-dene', work / 'w.png', '--renk', colour, '--sekme', tab, '--bekle', 1500, '--ara', 300, '--ana-bas', 1, '--parola-dene', 'attack-pass-1',
                       '--sonuc', work / 'r.txt', '--kasa-yolu', own, '--cuzdan-programi', lost, *more)

    ways = {
        'send': lambda: room(0, '--alan1', address, '--alan2', '1.5', '--onay-dene', 'bos'),
        'buy a name': lambda: room(0, '--alan1', 'abcde', '--onay-dene', 'bos', colour=3),
        'a payment for a site': lambda: picture(node.port, '--kapi-dene', 8, '--kapi-anahtar', key, '--kasa-yolu', own, '--parola-dene', 'attack-pass-1', '--cuzdan-programi', lost, '--onay-dene', 'bos'),
        'a new wallet': lambda: picture(node.port, '--pencere-dene', work / 'w.png', '--kapi-pencere-tur', 'sec'),
        'mine': lambda: room(3),
    }
    for network, right, wrong in [('', ('ilk JJ a\u011f\u0131', 'the first JJ network'), ('para de\u011feri yok', 'no money value')),
                                  ('a-net', ('para de\u011feri yok', 'no money value'), ('ilk JJ a\u011f\u0131', 'the first JJ network'))]:
        how['network'] = network
        for what, way in ways.items():
            waiting[:] = [{'no': f'n{time.time_ns()}', 'site': 'pazar.jj', 'is': {'is': 'ode', 'kime': address, 'miktar': '1.5'}}] if 'site' in what else []
            code, log = way()
            said = [x for x in log.splitlines() if 'ag yazisi:' in x]
            check(f"{what}: the window names the network as it is ({network or 'no name'}, called a test network)", said and all(any(r in x for r in right) and not any(w in x for w in wrong) for x in said),
                  f'{code} {said[:2]} {log[-400:]}')


def closing():
    """the program is closed, or goes to another network, while something runs"""
    make_wallet()
    rules = {'network': NET, 'minFee': 100000, 'feeHeight': 1, 'nameCommitHeight': 1, 'transferHeight': 1}
    node = Node(lambda h, path, body: {'bos': True, 'fiyat': 100000000} if path.startswith('/name/') else {'/rules': rules, '/status': status(rulesHash='aa', kural=rules)}.get(path, {}))

    def go(steps, *more, seconds=60):
        return picture(node.port, '--takas-tam', 1, '--takas-dene', steps, *more, seconds=seconds)

    asked = 'once soruluyor'
    for wait, steps, times, what in [
            (90, 'isim:abcde;oturum:0;kapat;bekle:700;kapan:473;bekle:700;kapat;bekle:700;kapan:474;cikti', 2, 'closed while a name is bought: asked, stays after a no, closes after a yes'),
            (90, 'isim:abcde;aggec;bekle:700;kapan:473;bekle:700;kapan:0', 1, 'another network while a name is bought: asked, stays after a no'),
            (6, 'isim:abcde;kapat;bekle:9000;kapan:0;kapat;cikti', 1, 'the name is bought while the question stands there: the question goes')]:
        code, log = go(steps, '--parola-dene', 'attack-pass-1', '--kasa-yolu', work / 'k.json', '--cuzdan-programi', wallet_that_says('ERROR: x', wait=wait), '--onay-dene', 'dogru', '--dil', 'tr')
        check(what, code == 0 and (log.count(asked) or log.count('asked first')) == times, f'{code} {log[-600:]}')
        check('and no password is missing meanwhile', 'takas-dene: isim, eksik: Bir isim zaten' in log and 'eksik: Kasa' not in log, log[-600:])
    # money that is on its way: the same question, and it can be answered while the window waits for the wallet program. Windows itself is told why it should not end now
    slow, address = wallet_that_says('ERROR: x', wait=50), wallet('address', '0').stdout.decode().strip()
    for language, steps, times, what in [
            ('tr', 'oturum:1;gonder:{};oturum:0;kapat;bekle:700;kapan:473;bekle:700;kapan:0;kapat;bekle:700;enter:474', 2, 'closed while a payment is sent: asked, stays after a no, closes after a yes'),
            ('en', 'gonder:{};aggec;bekle:700;kapan:473;kapat;bekle:700;enter:474', 2, 'another network while a payment is sent: asked')]:
        code, log = go(steps.format(address), '--dil', language, '--parola-dene', 'attack-pass-1', '--kasa-yolu', work / 'k.json', '--cuzdan-programi', slow, '--onay-dene', 'dogru', seconds=40)
        check(what, code == 0 and (log.count(asked) or log.count('asked first')) == times and (work / 'jobs.txt').read_text().split()[-1] == 'send', f'{code} {log[-600:]}')
        check('and no password is missing meanwhile', 'takas-dene: odeme, eksik: .' in log, log[-600:])
    # a name is in the list of its owner only some blocks after the wallet has said that it is done
    began, program = time.time(), wallet_that_says('done', wait=1)
    blocks = Node(lambda h, path, body: {'bos': True, 'fiyat': 100000000} if path.startswith('/name/') else {'/rules': rules, '/status': status(rulesHash='aa', kural=rules, yukseklik=41 + int(time.time() - began) // 3)}.get(path, {}))
    py, listed = work / 'wallet.py', work / 'listed.txt'
    listed.write_text('')
    py.write_text((py.read_text()[:-len('sys.exit(1)\n')] + 'sys.exit(0)\n').replace("elif job[0] in ('resolve', 'address'):", f"elif job[0] == 'names':\n    n = len(open({str(listed)!r}).read())\n    open({str(listed)!r}, 'a').write('x')\n    print('abcde.jj  (account 0)' if n > 2 else 'You have no name yet. Type a name, enter your password, register it.')\nelif job[0] in ('resolve', 'address'):"))
    code, log = picture(blocks.port, '--takas-tam', 1, '--takas-dene', 'isim:abcde;bekle:20000', '--parola-dene', 'attack-pass-1', '--kasa-yolu', work / 'k.json', '--cuzdan-programi', program, '--onay-dene', 'dogru', '--dil', 'tr')
    check('a name that was bought comes into the list by itself, and it is not read for ever', code == 0 and log.count('oda listesi yine okundu: 1 satir') == 1 and len(listed.read_text()) == 4, f'{code} {len(listed.read_text())} {log[-700:]}')
    # and one that never comes: opened, after the purchase, and with the next five blocks
    listed.write_text('')
    began = time.time()
    py.write_text(py.read_text().replace('if n > 2 else', 'if n > 99 else'))
    code, log = picture(blocks.port, '--takas-tam', 1, '--takas-dene', 'isim:abcde;bekle:32000', '--parola-dene', 'attack-pass-1', '--kasa-yolu', work / 'k.json', '--cuzdan-programi', program, '--onay-dene', 'dogru', '--dil', 'tr')
    check('a name that never comes into the list is looked for with five blocks and no more', code == 0 and 'yine okundu' not in log and len(listed.read_text()) == 7 and time.time() - began > 28, f'{code} {len(listed.read_text())} {log[-700:]}')
    code, log = go('mesgul:50000;kapat;cikti', seconds=30)
    check('closed while a job is waited for: the program ends, and not only when the job does', code == 0 and 'mesgul' in log and 'bekleme bitti' not in log, f'{code} {log[-600:]}')


def a_name_that_moves():
    """whose name it is, the node says: the address is on the screen before the password, and what goes out goes there"""
    make_wallet()
    here, there = (wallet('address', str(n)).stdout.decode().strip() for n in (0, 1))
    node = Node(lambda h, path, body: {'/rules': {'network': NET}, '/status': status(rulesHash='aa')}.get(path, {}))
    program = wallet_that_says('x')
    # the first time it is looked up it is one address, from then on another
    py = work / 'wallet.py'
    text = py.read_text()
    assert repr(here) in text
    seen = work / 'seen.txt'
    text = text.replace(f'    print({here!r})', f"    import os; first = job[0] == 'address' or not os.path.exists({str(seen)!r}); job[0] == 'resolve' and open({str(seen)!r}, 'a').close()\n    print({here!r} if first else {there!r})")
    py.write_text(text)
    for command, colour, fields in [('msg-send', 1, ('ayse', 'hello')), ('mail-send', 2, ('ayse', 'a subject', 'hello'))]:
        for presses in (1, 2):
            for f in (seen, work / 'whole.txt'):
                f.unlink(missing_ok=True)
            more = [x for i, f in enumerate(fields) for x in (f'--alan{i + 1}', f)]
            code, log = picture(node.port, '--ozellik-dene', work / 'w.png', '--renk', colour, '--bekle', 1500, '--ana-bas', presses, '--parola-dene', 'attack-pass-1', '--sonuc', work / 'r.txt',
                                '--kasa-yolu', work / 'k.json', '--cuzdan-programi', program, *more)
            sent = [json.loads(x) for x in (work / 'whole.txt').read_text().splitlines()] if (work / 'whole.txt').exists() else []
            sent = [x for x in sent if x[0] == command]
            check(f'{command} to a name, pressed {presses} times', here in log and (not sent if presses == 1 else [x[1] for x in sent] == [here]), f'{code} {sent} {log[-500:]}')
    # what was sent leaves the form and nothing else does; when it has not gone the text stays
    for command, colour, line, fields in [('msg-send', 1, 'message sent -> x', (here, 'hello')), ('mail-send', 2, 'mail delivered -> x', (here, 'a subject', 'hello'))]:
        for sent in (True, False):
            program = wallet_that_says(line if sent else 'ERROR: x')
            if sent:
                py.write_text(py.read_text().replace('    sys.exit(1)\n', "    sys.exit(0 if job[0] == 'mail-send' or job[0] == 'msg-send' else 1)\n"))
            more = [x for i, f in enumerate(fields) for x in (f'--alan{i + 1}', f)]
            code, log = picture(node.port, '--ozellik-dene', work / 'w.png', '--renk', colour, '--bekle', 1500, '--ana-bas', 1, '--parola-dene', 'attack-pass-1', '--sonuc', work / 'r.txt',
                                '--kasa-yolu', work / 'k.json', '--cuzdan-programi', program, *more)
            left = [len(fields[0]), *([0] * (len(fields) - 1) if sent else map(len, fields[1:])), 0][:3]
            said = (work / 'r.txt').read_text(encoding='utf-8')
            check(f"{command} {'has gone: its text leaves the form, and the time is said' if sent else 'has not gone: its text stays'}",
                  code == 0 and f'oda alanlari: {left[0]}, {left[1]}, {left[2]} harf' in log and (said[2:3] == ':' and said[:2].isdigit()) == sent, f'{code} {left} {said} {log[-500:]}')
    # the wallet program crashes behind a button: the log names the job and the code, and nothing that was typed
    crash = work / 'crash.cmd'
    crash.write_text('@exit -1073741819\n')
    code, log = picture(node.port, '--ozellik-dene', work / 'w.png', '--renk', 1, '--bekle', 1500, '--ana-bas', 1, '--parola-dene', 'attack-pass-1', '--sonuc', work / 'r.txt',
                        '--kasa-yolu', work / 'k.json', '--cuzdan-programi', crash, '--alan1', here, '--alan2', 'hello')
    line = [x for x in log.splitlines() if '0xc0000005' in x and ': msg-send: ' in x]
    check('a crash of the wallet program is in the log, with its job', code == 0 and len(line) == 1 and 'attack-pass-1' not in log and 'hello' not in line[0] and here not in line[0], f'{code} {log[-500:]}')
    # the wallet needs a while: what stands in the form by then was not sent, neither another text in this room nor the same text in the next one
    program = wallet_that_says('message sent -> x')
    py.write_text(py.read_text().replace('    sys.exit(1)\n', "    __import__('time').sleep(4 if job[0] == 'msg-send' else 0)\n    sys.exit(0 if job[0] == 'msg-send' else 1)\n"))
    for what, more, left in [('another text', ('--arada-yaz', 'the next one'), (62, 12, 0)), ('another room', ('--oda-degis', 1), (0, 5, 0))]:
        code, log = picture(node.port, '--ozellik-dene', work / 'w.png', '--renk', 1, '--bekle', 1500, '--ana-bas', 1, '--parola-dene', 'attack-pass-1', '--sonuc', work / 'r.txt',
                            '--kasa-yolu', work / 'k.json', '--cuzdan-programi', program, '--alan1', here, '--alan2', 'hello', *more)
        said = (work / 'r.txt').read_text(encoding='utf-8')
        check(f'a message has gone and {what} stands there by then: it stays', code == 0 and said[2:3] == ':' and said[:2].isdigit() and f'oda alanlari: {left[0]}, {left[1]}, {left[2]} harf' in log and (what == 'another room' or 'arada: is 1, eksik: ' + chr(10) in log), f'{code} {log[-700:]}')
    code, log = picture(node.port, '--takas-tam', 1, '--takas-dene', 'bekle:1000')
    check('the picture listens to whether its user leaves the computer', code == 0 and 'bekci: oturum dinleniyor' in log, f'{code} {log[-500:]}')
    code, log = picture(node.port, '--takas-tam', 1, '--dinlenmez', 1, '--dil', 'tr', '--takas-dene', 'bekle:5000')
    check('and asks again when Windows refuses at first, and says both', code == 0 and 0 <= log.find('kilitlenmesi dinlenemiyor') < log.find('kilitlenmesi artik dinleniyor'), f'{code} {log[-500:]}')


NOT_COUNTED = ('klas\u00f6rde yazan say\u0131lmaz', 'what the folder says does not count')


def ours(folder, own=True):
    """as if `jjnet setup` had made this folder, or nobody had ever been asked about it"""
    at = work / 'state' / 'JJ' / 'folders.json'
    at.parent.mkdir(parents=True, exist_ok=True)
    if not own:
        (pathlib.Path(folder) / 'dugum.txt').unlink(missing_ok=True)  # the log of an earlier trial
    at.write_text(json.dumps({'\\\\?\\' + os.path.realpath(folder): {'by': 'setup', 'at': str(folder), 'digest': about_folder(folder)['digest']}} if own else {}))


def about_folder(folder):
    return json.loads(subprocess.run([str(exe), 'folder', '--data', str(folder)], capture_output=True, creationflags=IDLE, timeout=120).stdout)


class Pipes:
    """pipes of this computer with these names, and which of them somebody has opened"""
    def __init__(self, *names):
        import ctypes
        self.k = ctypes.WinDLL('kernel32', use_last_error=True)
        self.error = ctypes.get_last_error
        self.k.CreateNamedPipeW.restype = self.k.CreateFileW.restype = ctypes.c_void_p
        self.k.ConnectNamedPipe.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
        # 3: both ways · 1: does not wait
        self.pipes = {n: self.k.CreateNamedPipeW('\\\\.\\pipe\\' + n, 3, 1, 8, 512, 512, 0, None) for n in names}
        assert all(p not in (None, ctypes.c_void_p(-1).value) for p in self.pipes.values()), self.error()
        assert not self.by()
        open('\\\\localhost\\pipe\\' + names[-1], 'rb').close()  # it does notice
        assert self.by() == [names[-1]], self.by()
        self.k.DisconnectNamedPipe.argtypes = [ctypes.c_void_p]
        self.k.DisconnectNamedPipe(self.pipes[names[-1]])
        assert not self.by()

    def by(self):
        # 536: still waits for the first one
        return [n for n, p in self.pipes.items() if self.k.ConnectNamedPipe(p, None) or self.error() != 536]


def folders():
    """a folder made by somebody else, and a node that answers where the folder's own node should"""
    f = work / 'folder'
    f.mkdir()
    rules = {'network': NET, 'minFee': 100000, 'seeds': ['http://127.0.0.1:4', 'http://127.0.0.1:5']}
    (f / 'rules.json').write_text(json.dumps(rules))
    (f / 'kapi-anahtari.txt').write_text('abc123')
    out = work / 'folder.txt'

    def about(node_rules, port=True, **options):
        node = Node(lambda h, p, b: {'/status': status(rulesHash=node_rules), '/rules': rules}.get(p, []))
        (f / 'join.json').write_text(json.dumps({'node': {**({'port': str(node.port)} if port else {}), **options}}))
        (work / 'nodes.json').unlink(missing_ok=True)
        code, _ = picture(node.port, '--klasor-dene', f, '--sonuc', out)
        return code, out.read_text(encoding='utf-8') if out.exists() else ''

    p = subprocess.run([str(exe), 'folder', '--data', str(f)], capture_output=True, creationflags=IDLE, timeout=120)
    said = json.loads(p.stdout)
    for port in (True, False):
        code, t = about(said['rulesHash'], port)
        check(f'the node of the folder gets the key (port written: {port})', code == 0 and 'key 1' in t, f'{code} {t}')
        code, t = about('0' * 64, port)
        check(f'a node with the same name and other rules does not (port written: {port})', code == 0 and 'key 1' not in t and 'key 0' in t, f'{code} {t}')
    # all that decides where this node goes is said before the folder is added
    code, t = about(said['rulesHash'])
    port = json.loads((f / 'join.json').read_text())['node']['port']
    check('the rules, the port and the seeds of the folder', code == 0 and all(x in t for x in (said['rulesHash'], f': {port}\n', 'http://127.0.0.1:4, http://127.0.0.1:5')), f'{code} {t}')
    check('its own network is no other one', 'bilinen bir a\u011f\u0131n ad\u0131' not in t and 'name of a known network' not in t, t)
    code, t = about('0' * 64)
    check('a folder with the name of a network that is known here, and other rules', code == 0 and ('bilinen bir a\u011f\u0131n ad\u0131' in t or 'name of a known network' in t), f'{code} {t}')
    for record, tr, en in [({'fromGenesis': True}, 'g\u00fcvenilerek', 'on trust'), ({'checkpoint': {'height': 77, 'hash': 'ab' * 32}}, '77. blok, ' + 'ab' * 32, 'block 77, ' + 'ab' * 32)]:
        (f / 'join.json').write_text(json.dumps({**record, 'node': {}}))
        ours(f)
        (work / 'nodes.json').unlink(missing_ok=True)
        code, _ = picture(1, '--klasor-dene', f, '--sonuc', out)
        t = out.read_text(encoding='utf-8')
        check(f'where its chain begins, a folder of our own: {list(record)[0]}', code == 0 and (tr in t or en in t) and not any(x in t for x in NOT_COUNTED), f'{code} {t}')
        ours(f, own=False)
        (work / 'nodes.json').unlink(missing_ok=True)
        code, _ = picture(1, '--klasor-dene', f, '--sonuc', out)
        t = out.read_text(encoding='utf-8')
        check(f'where its chain begins, a folder of somebody else: {list(record)[0]}', code == 0 and any(x in t for x in NOT_COUNTED) and 'ab' * 32 not in t, f'{code} {t}')
    for options, mines in [({}, True), ({'mine': False}, True), ({'mine': 'false'}, True), ({'mine': '1'}, True), ({'mine': '0'}, False)]:
        code, t = about('0' * 64, **options)
        check(f'the folder says {options}: mining is shown as the node does it', code == 0 and (('Kazma: a\u00e7\u0131k' in t or 'Mining: on' in t) == mines), f'{code} {t}')
    many = [f'http://computer-{i}.example:7' for i in range(40)]
    for what, options in [('peers', {'peers': ','.join(['http://a.example:1'] * 30 + many + ['no address'])}), ('seeds', {})]:
        (f / 'rules.json').write_text(json.dumps(dict(rules, seeds=many + ['http://it was checked:1'] if what == 'seeds' else [])))
        code, t = about('0' * 64, **options)
        shown = t.count('.example:')
        rest = 40 + (what == 'peers') - shown
        check(f'a long list of {what}: each once, and how many are not shown', code == 0 and 5 < shown < 40 and any(f', {x}' in t for x in (f've {rest} tane daha (1 tanesi', f'and {rest} more (1 ')) and 'it was checked' not in t, f'{code} {t}')
    (f / 'rules.json').write_text(json.dumps(rules))
    # a chain in the folder: said before it is added, and no reason to start the folder's node without the checks of a first start
    far = pathlib.Path(tempfile.mkdtemp(prefix='jj-attacks-far-'))  # not below the picture's own folder: that is where it keeps the networks it set up itself
    shutil.copy(f / 'rules.json', far)
    (far / 'zincir.jsonl').write_text('{}\n' * 12)
    (far / 'join.json').write_text(json.dumps({'node': {'port': '9'}}))
    (work / 'nodes.json').unlink(missing_ok=True)
    started, program = work / 'started.txt', work / 'program.cmd'
    program.write_text(f'@if "%1"=="folder" ("{exe}" %*) else if "%1"=="folder-yes" ("{exe}" %*) else (>>"{started}" echo %*)\n')
    code, _ = picture(1, '--klasor-dene', far, '--sonuc', out, '--cuzdan-programi', program)
    t, s = out.read_text(encoding='utf-8'), started.read_text() if started.exists() else ''
    check('the chain that the folder brings is said', code == 0 and ('12 blok' in t or '12 blocks' in t), f'{code} {t}')
    check('and its node starts with the checks of a first start', s.startswith('node --data') and '--check-entry 1' in s, s)
    # whose folder it is does not depend on where it lies: only what the setup made starts as it was set up, anything else after a question, and then with the checks
    inside, link = work / 'zincir-9', work / 'zincir-8'
    shutil.copytree(far, inside)
    subprocess.run(['cmd', '/c', 'mklink', '/J', str(link), str(far)], capture_output=True, check=True)
    list_ = work / 'nodes.json'
    for what, d in [('in the JJ folder', inside), ('elsewhere', far)]:
        def start(answer):
            started.unlink(missing_ok=True)
            list_.write_text(json.dumps([str(far)] if d == far else []))
            code, log = picture(1, '--klasor-dene', d, '--evet-dene', answer, '--sonuc', out, '--cuzdan-programi', program)
            return code, started.read_text() if started.exists() else '', 'klasor soruldu' in log
        ours(d)
        code, s, asked = start(0)
        check(f'our own folder, {what}: its node starts as it was set up, without a question', code == 0 and s.startswith('node --data') and '--check-entry' not in s and not asked, f'{code} {s} {asked}')
        ours(d, own=False)
        code, s, asked = start(0)
        check(f'a foreign folder, {what}: a no, and nothing starts', code == 0 and not s and asked, f'{code} {s} {asked}')
        code, s, asked = start(2)
        check(f'a foreign folder, {what}: nothing starts it without the question', code == 0 and not s and not asked, f'{code} {s} {asked}')
        code, s, asked = start(1)
        check(f'a foreign folder, {what}: a yes, and it starts with the checks', code == 0 and s.startswith('node --data') and '--check-entry 1' in s and asked, f'{code} {s} {asked}')
        code, s, asked = start(0)
        check(f'a foreign folder, {what}: later without a question, still with the checks', code == 0 and '--check-entry 1' in s and not asked, f'{code} {s} {asked}')
    # a link is not followed before a yes: not in the menu, so there is nothing to choose. A folder in the JJ folder, one in the list of places, one on the way there, and one of the three files
    way, leads = work / 'way', work / 'zincir-7'
    subprocess.run(['cmd', '/c', 'mklink', '/J', str(way), str(far.parent)], capture_output=True, check=True)
    shutil.copytree(far, leads, ignore=shutil.ignore_patterns('rules.json', 'dugum.txt'))
    subprocess.run(['cmd', '/c', 'mklink', '/J', str(leads / 'rules.json'), str(far)], capture_output=True, check=True)
    for what, d, places in [('in the JJ folder', link, []), ('in the list of places', link, [str(link)]), ('on the way there', way / far.name, [str(way / far.name)]), ('one of its files', leads, [str(leads)])]:
        ours(far, own=False)
        started.unlink(missing_ok=True)
        list_.write_text(json.dumps(places))
        code, log = picture(1, '--klasor-dene', d, '--evet-dene', 1, '--sonuc', out, '--cuzdan-programi', program)
        t = out.read_text(encoding='utf-8')
        check(f'a link, {what}: not listed, not asked about, not started', code == 0 and str(d) not in t and 'klasor soruldu' not in log and 'klasor acilmaz' not in log and not started.exists(), f'{code} {t} {log[-300:]}')
        list_.write_text('[]')
        code, _ = picture(1, '--klasor-dene', d, '--sonuc', out)
        t = out.read_text(encoding='utf-8')
        check(f'nor can it be added, {what}', code == 0 and t.startswith('0 ') and list_.read_text() == '[]', f'{code} {t} {list_.read_text()}')
    way.rmdir()
    (leads / 'rules.json').rmdir()
    shutil.rmtree(leads)
    # a yes, and the word of the setup, are for what was in the folder then. Whatever changes in it afterwards by another hand: the question again
    make_wallet()
    address = wallet('address', '0').stdout.decode().strip()
    list_.write_text('[]')
    join = inside / 'join.json'
    before = join.read_text()

    def replaced():
        shutil.rmtree(inside)
        shutil.copytree(far, inside)
        (inside / 'join.json').write_text(json.dumps({'fromGenesis': True, 'node': {'port': '9'}}))

    changes = {
        'another folder in its place': replaced,
        'an archive unpacked over it': lambda: (inside / 'rules.json').write_text(json.dumps({**rules, 'seeds': ['http://127.0.0.1:6']})),
        'another address for the reward': lambda: join.write_text(json.dumps({'node': {'port': '9', 'reward': address}})),
        'a checkpoint': lambda: join.write_text(json.dumps({'checkpoint': {'height': 7, 'hash': 'ab' * 32}, 'node': {'port': '9'}})),
        'a key for the rewards': lambda: (inside / 'kimlik.json').write_text(
            json.dumps({'gizli': '302e020100300506032b657004220420' + '11' * 32})),
        'the decision about a halt': lambda: (inside / 'finality-halt.json').write_text(json.dumps({'reason': 'x', 'fork': 1, 'time': 1, 'resolved': 'cd' * 32})),
    }

    def go(answer, *more, prog=program):
        started.unlink(missing_ok=True)
        code, log = picture(9, *more, '--evet-dene', answer, '--cuzdan-programi', prog)
        return code, started.read_text() if started.exists() else '', log.count('klasor soruldu')

    chosen = ('--klasor-dene', inside, '--sonuc', out)
    for what, change in changes.items():
        for by in ('setup', 'asked'):
            shutil.rmtree(inside)
            shutil.copytree(far, inside)
            ours(inside, own=by == 'setup')
            code, s, asked = go(1, *chosen)
            check(f'{by}: started ({what} comes later)', code == 0 and ('--check-entry 1' in s) == (by == 'asked') and asked == (by == 'asked'), f'{code} {s} {asked}')
            change()
            code, s, asked = go(0, *chosen)
            check(f'{by}, then {what}: asked again, and a no starts nothing', code == 0 and not s and asked == 1, f'{code} {s} {asked}')
    # the folder changes while the question stands on the screen: the yes was for something else
    shutil.rmtree(inside)
    shutil.copytree(far, inside)
    ours(inside, own=False)
    other, quick = work / 'other.json', work / 'quick.cmd'
    other.write_text(json.dumps({'node': {'port': '9', 'reward': address}}))
    quick.write_text(f'@if "%1"=="folder" ("{exe}" %*) else if "%1"=="folder-yes" (copy /y "{other}" "{join}" >nul & "{exe}" %*) else (>>"{started}" echo %*)\n')
    code, s, asked = go(1, *chosen, prog=quick)
    check('a folder that changes behind the question: the yes does not count', code == 0 and not s and asked == 1 and about_folder(inside)['whose'] is None, f'{code} {s} {asked}')
    # a path is one argument and nothing more, wherever it was written
    join.write_text(before)
    ours(inside, own=False)
    noted = work / 'state' / 'JJ' / 'folders.json'
    # with `..` behind the quotation mark Windows finds the files of the folder, so the picture asks jjnet about it
    evil = [f'C:\\x" --asked 1 --data "C:\\..{str(far)[2:]}', f'C:\\x" --check-entry 0 --data "C:\\..{str(far)[2:]}', f'C:\\x" --asked 1 --data "{far}', f'{far}" --check-entry 0 --data "{far}', f'C:\\x" folder-yes "{far}', f'{far}\\', f'{far}\\..\\{far.name}', f'{far}\n']
    list_.write_text(json.dumps(evil))
    code, s, asked = go(2, *chosen)
    check('a quotation mark in the list of places: nobody is asked in the name of the user', code == 0 and not s and not asked and far.name not in noted.read_text() and about_folder(far)['whose'] is None, f'{code} {s} {noted.read_text()}')
    ini = work / 'yasayan-resim.ini'
    kept = ini.read_bytes() if ini.exists() else None
    launch = ('--takas-tam', 1, '--takas-dene', 'bekle:12000')  # the whole picture, outside the screen
    for path in evil:
        ini.write_text(f'[ag]\nbaslattigim={path.strip()}\n', encoding='utf-16')
        list_.write_text(json.dumps([path]))
        code, s, asked = go(1, *launch)
        check(f'the same in the settings: {path!r}', not s and not asked and about_folder(far)['whose'] is None, f'{code} {s} {asked}')
    ours(inside, own=False)
    odd = work / "zincir 7 & --asked 1 %TEMP%"
    shutil.copytree(far, odd, ignore=shutil.ignore_patterns('dugum.txt'))
    list_.write_text('[]')
    code, s, asked = go(1, '--klasor-dene', odd, '--sonuc', out, prog=exe)
    # the node writes its own key into the folder and then notes the folder with it; between the two the folder counts as changed. Only a look after the key says that the yes still counts
    end, still = time.time() + 30, None
    while still != 'asked' and time.time() < end:
        still = about_folder(odd)['whose'] if (odd / 'kimlik.json').exists() else None
        time.sleep(0.1)
    check('a folder with a strange name is asked about, and the yes is for it', code == 0 and asked == 1 and still == 'asked' and about_folder(inside)['whose'] is None, f'{code} {asked} {still} {noted.read_text()}')
    subprocess.run([str(exe), 'stop', '--data', str(odd), '--port', '9'], capture_output=True, creationflags=IDLE, timeout=120)
    shutil.rmtree(odd, ignore_errors=True)
    # the node that belongs to the picture lies in a folder from before there was a list: the picture asks when it opens, and does not only write it into the log
    ini.write_text(f'[ag]\nbaslattigim={inside}\n', encoding='utf-16')
    code, s, asked = go(0, *launch)
    check('a node from before the list, at the start of the picture: the question, and a no starts nothing', not s and asked == 1, f'{code} {s} {asked}')
    code, s, asked = go(1, *launch)
    check('a yes, and it starts with the checks', s.startswith('node --data') and '--check-entry 1' in s and asked == 1, f'{code} {s} {asked}')
    code, s, asked = go(0, *launch)
    check('and the next time without a question', s.startswith('node --data') and '--check-entry 1' in s and not asked, f'{code} {s} {asked}')
    ours(inside)
    code, s, asked = go(0, *launch)
    check('one that the setup made: without a question, as it was set up', s.startswith('node --data') and '--check-entry' not in s and not asked, f'{code} {s} {asked}')
    # a folder from somebody else brings rules, options and a chain. With a node's own files in it there is no question and no yes, only the sentence that names them
    ini.unlink()
    for name in ('hizmet.jsonl', 'anchors.json', 'known-peers.json', 'peer-ids.json', 'noise-key.json', 'saat.json', 'kimlik.json', 'kural.json', 'verified-chain.json', 'oy-kaydi.jsonl', 'dosya'):
        shutil.rmtree(inside)
        shutil.copytree(far, inside)
        ours(inside, own=False)
        if name == 'dosya':
            (inside / name).mkdir()
        else:
            (inside / name).write_text(json.dumps({'gizli': '302e020100300506032b657004220420' + '11' * 32}) if name == 'kimlik.json' else '{}\n')
        started.unlink(missing_ok=True)
        code, log = picture(9, *chosen, '--evet-dene', 1, '--cuzdan-programi', program)
        end = [x for x in log.splitlines() if 'klasor acilmaz: ' in x]
        check(f'a foreign folder with {name}: not started and not asked about', code == 0 and not started.exists() and 'klasor soruldu' not in log and len(end) == 1 and f'"{name}"' in log.splitlines(), f'{code} {end} {log[-600:]}')
        p = subprocess.run([str(exe), 'folder-yes', str(inside), about_folder(inside)['digest']], capture_output=True, creationflags=IDLE, timeout=120)
        check(f'nor does jjnet take a yes to it ({name})', p.returncode == 1 and name.encode() in p.stderr and about_folder(inside)['whose'] is None, f'{p}')
    # a whole node that nobody noted, the one that the settings name or that the picture was opened with: refused with the names, whatever the answer would be, and the setup is offered
    shutil.rmtree(inside)
    shutil.copytree(far, inside)
    (inside / 'hizmet.jsonl').write_text('{}\n')
    for by in ('settings', 'double-click'):
        ours(inside, own=False)
        ini.unlink(missing_ok=True)
        if by == 'settings':
            ini.write_text(f'[ag]\nbaslattigim={inside}\n', encoding='utf-16')
        started.unlink(missing_ok=True)
        code, log = picture(9, *launch, '--evet-dene', 1, '--cuzdan-programi', program, *(('--ilk-klasor', inside, '--ilk-kapi', 9) if by == 'double-click' else ()))
        s = started.read_text() if started.exists() else ''
        check(f'a whole node that nobody noted, by {by}: refused, and the setup', 'klasor soruldu' not in log and '"hizmet.jsonl"' in log.splitlines() and s.strip() == 'picture --setup' and about_folder(inside)['whose'] is None, f'{code} {s} {log[-900:]}')
    # noted once, and changed since: it is asked about, with the sentence that it is a whole node; a yes starts it with the checks
    ours(inside)
    join.write_text(json.dumps({'node': {'port': '9', 'reward': address}}))
    whole = ('b\u00fct\u00fcn bir d\u00fc\u011f\u00fcm var', 'holds a whole node')
    ini.write_text(f'[ag]\nbaslattigim={inside}\n', encoding='utf-16')
    for answer in (0, 1):
        started.unlink(missing_ok=True)
        code, log = picture(9, *launch, '--evet-dene', answer, '--cuzdan-programi', program)
        s = started.read_text() if started.exists() else ''
        check(f'a whole node in the list that has changed, answer {answer}', log.count('klasor soruldu') == 1 and any(x in log for x in whole) and '"hizmet.jsonl"' in log.splitlines() and (s.startswith('node --data') and '--check-entry 1' in s if answer else not s), f'{code} {s} {log[-900:]}')
    (inside / 'hizmet.jsonl').unlink()
    # opened by double-click with a folder that nobody was asked about: nothing of it is written down before the yes, and after a no comes the setup
    for answer in (0, 1):
        ours(inside, own=False)
        ini.unlink(missing_ok=True)
        code, s, asked = go(answer, *launch, '--ilk-klasor', inside, '--ilk-kapi', 9)
        t = ini.read_bytes().decode('utf-16', 'ignore') + ini.read_bytes().decode('latin-1') if ini.exists() else ''
        check(f'opened with a foreign folder, answer {answer}', asked == 1 and (inside.name in t) == bool(answer) and ('kapi=9' in t) == bool(answer) and (s.startswith('node --data') if answer else s.strip() == 'picture --setup'), f'{code} {s} {asked} {t}')
    # the question waits until no job is waited for: it would run inside that job, and a yes would answer for a window that is not finished
    ours(inside, own=False)
    ini.write_text(f'[ag]\nbaslattigim={inside}\n', encoding='utf-16')
    code, log = picture(9, *launch, '--mesgul', 4000, '--evet-dene', 0, '--cuzdan-programi', program)
    check('the question at the start comes after the job that is waited for', 'bekleme bitti' in log and log.count('klasor soruldu') == 1 and log.index('bekleme bitti') < log.index('klasor soruldu'), log[-600:])
    # paths that lead off this computer: to look at one is a connection already. A pipe of this computer notices who knocks, by each of its names
    ini.unlink(missing_ok=True)
    knocked = Pipes('rules.json', 'join.json', 'jj-attack')
    list_.write_text(json.dumps([p + q for p in ('\\\\localhost\\pipe', '\\\\?\\UNC\\localhost\\pipe', '\\\\.\\pipe', '\\\\?\\pipe', '//localhost/pipe', '\\\\?\\GLOBALROOT\\Device\\NamedPipe') for q in ('', '\\jj-attack')]))
    code, s, asked = go(1, *launch)
    check('places on another computer and devices in the list: nobody looks there', not knocked.by() and not s and not asked, f'{code} {s} {asked} {knocked.by()}')
    ini.unlink(missing_ok=True)
    if kept is not None:
        ini.write_bytes(kept)
    list_.unlink()
    link.rmdir()
    ours(far, own=False)
    shutil.rmtree(far, ignore_errors=True)


def the_place_changes():
    """another network is chosen between the moment a form is on the screen and the press: nothing may go there that was typed for the first one"""
    make_wallet()
    other, turn = 'other-test-1', work / 'turn'
    how = {'first': NET}
    node = Node(lambda h, path, body: {'/rules': {'network': name()}, '/status': status(rulesHash='aa', kural={'network': name()})}.get(path, {}))

    def name():
        return other if turn.exists() else how['first']

    keys = work / 'cuzdanlar'
    keys.mkdir(exist_ok=True)
    for n in (NET, other):
        if not (keys / f'{n}.json').exists():
            assert wallet('create', sec={'keystore': str(keys / f'{n}.json'), 'network': n}).returncode == 0
    if not (work / 'cuzdan.json').exists():
        assert wallet('create', sec={'keystore': str(work / 'cuzdan.json')}).returncode == 0
    address = wallet('address', '0').stdout.decode().strip()
    amount = lambda n, coin='JJ', places=8: {'units': n, 'places': places, 'coin': coin}
    offer = {'id': 'ab' * 32, 'maker': address, 'slot': 0, 'sellsJJ': True, 'until': int(time.time() * 1000) + 86400000, 'jj': amount(500000000), 'least': amount(100000000), 'other': amount(1000000, 'NIM-test', 5)}
    asked = work / 'asked.txt'
    py, program = work / 'desk.py', work / 'desk.cmd'
    py.write_text(f"""import json, sys, time
r = json.loads(sys.stdin.buffer.readline())
job, sec = r['kalan'], r['sec']
if job[0] == 'address':
    time.sleep(9 if __import__('os').path.exists({str(work / 'slow-address')!r}) else 0)
if job[0] in ('resolve', 'msg-send'):
    time.sleep(5 if __import__('os').path.exists({str(work / 'slow-room')!r}) else 0)
if job[0] in ('address', 'resolve'):
    print({address!r})
elif job[0] == 'offers':
    time.sleep(9 if __import__('os').path.exists({str(work / 'slow')!r}) else 0)
    print(json.dumps({{'type': 'offers', 'offers': [{offer!r}] if sec.get('expect-network') != {other!r} and not __import__('os').path.exists({str(work / 'gone')!r}) else []}}, separators=(',', ':')))
elif job[0] in ('swaps', 'names'):
    sys.exit(1)
else:
    open({str(asked)!r}, 'a').write(json.dumps([job[0], sec.get('expect-network'), sec['keystore'].replace(chr(92), '/').split('/')[-1]]) + chr(10))
    sys.exit(1)
""")
    program.write_text(f'@"{sys.executable}" "{py}"\n')

    def fresh(first=NET):
        how['first'] = first
        for f in (turn, asked, work / 'slow', work / 'slow-address', work / 'slow-room', work / 'gone'):
            f.unlink(missing_ok=True)

    def went():
        return [json.loads(x) for x in asked.read_text().splitlines()] if asked.exists() else []

    ILANVER, ANA, SATIR = 603, 604, 640
    forms = {
        'offer-post': (2, f'dugme:{ILANVER};yaz:0:5;yaz:1:10;yaz:2:attack-pass-1'),
        'offer-cancel': (2, f'dugme:{SATIR};yaz:2:attack-pass-1'),
        'swap-room': (0, 'yaz:0:attack-pass-1'),
    }
    press = f'dugme:{ANA};bekle:1500;soz'
    for job, (field, typed) in forms.items():
        fresh()
        code, log = picture(node.port, '--cuzdan-programi', program, '--takas-dene', f'ilan;{typed};yazili:{field};{press}')
        check(f'{job}: without a change it goes out, for the network on the screen', code == 0 and went() == [[job, NET, f'{NET}.json']], f'{code} {went()} {log[-600:]}')
        for timer in (False, True):
            fresh()
            # resim writes the file that makes the node name the other network
            code, log = picture(node.port, '--cuzdan-programi', program, '--takas-dene', f'ilan;{typed};yazili:{field};resim:{turn};bekle:6000;{"zaman;bekle:1500;soz;" if timer else ""}yazili:{field};{press};yazili:0')
            lines = [x for x in log.splitlines() if 'alan ' in x]
            check(f"{job}: another network before the press{', and the timer first' if timer else ''}: nothing goes out, and the screen says why", went() == [] and f'yer: {other}' in log and f'alan {field}: 13 harf' in log
                  and (code == 0 and ('Bu s\u0131rada a\u011f ya da hesap de\u011fi\u015fti' in log or 'the network or the account changed' in log))
                  and ': 13 harf' not in lines[-1], f'{code} {went()} {log[-900:]}')
    # the offers of the first network are not shown under the name of the second, also if their list arrives late
    fresh()
    (work / 'slow').touch()
    code, log = picture(node.port, '--cuzdan-programi', program, '--takas-dene', f'resim:{turn};bekle:6000;soz;zaman;soz;bekle:6000;soz')
    check('offers read for the first network do not appear under the second', code == 0 and [x.split('yer: ')[1].split('; soz')[0] for x in log.splitlines() if 'yer: ' in x] == [f'{NET}; ilan: 0', f'{other}; ilan: 0', f'{other}; ilan: 0'], f'{code} {log[-900:]}')
    # the same while the wallet looks up which offers are ours
    fresh()
    (work / 'slow-address').touch()
    code, log = picture(node.port, '--cuzdan-programi', program, '--takas-dene', f'resim:{turn};bekle:6000;soz;zaman;soz;bekle:6000;soz')
    check('nor while the address of the first network is looked up', code == 0 and [x.split('yer: ')[1].split('; soz')[0] for x in log.splitlines() if 'yer: ' in x] == [f'{NET}; ilan: 0', f'{other}; ilan: 0', f'{other}; ilan: 0'], f'{code} {log[-900:]}')
    # a row stays on the screen while a password is typed; what it shows may be gone from the list
    fresh()
    gone = work / 'gone'
    code, log = picture(node.port, '--cuzdan-programi', program, '--takas-dene', f'ilan;yaz:0:abc;resim:{gone};zaman;bekle:3000;soz;dugme:{SATIR};soz')
    check('a row whose offer is gone opens nothing', code == 0 and went() == [] and ('Liste bu arada de\u011fi\u015fti' in log or 'The list has changed meanwhile' in log), f'{code} {log[-900:]}')
    # a network without a name: no offer
    fresh('')
    code, log = picture(node.port, '--cuzdan-programi', program, '--takas-dene', f'bekle:3000;soz;dugme:{ILANVER};yaz:0:5;yaz:1:10;yaz:2:attack-pass-1;{press}')
    check('no offer is posted on a network without a name', went() == [] and code == 2, f'{code} {went()} {log[-600:]}')

    # the rooms: the sentence below the password, and the press
    rooms = {'msg-send': (1, 0, (address, 'hello')), 'mail-send': (2, 0, (address, 'a subject', 'hello')), 'site-publish': (3, 1, ('', 'a title', 'a text'))}
    for job, (colour, tab, fields) in rooms.items():
        for what, presses, more, right in [('without a change', 1, (), [[job, NET, f'{NET}.json']]), ('another network after the password is typed', 1, ('--don-dene', turn), []),
                                           ('and typed again below the new one', 2, ('--don-dene', turn), [[job, other, f'{other}.json']])]:
            fresh()
            texts = [x for i, f in enumerate(fields) if f for x in (f'--alan{i + 1}', f)]
            code, log = picture(node.port, '--ozellik-dene', work / 'w.png', '--renk', colour, '--sekme', tab, '--bekle', 1500, '--ara', 300, '--ana-bas', presses, '--parola-dene', 'attack-pass-1', '--sonuc', work / 'r.txt',
                                '--cuzdan-programi', program, *texts, *more, seconds=120)
            below = [x for x in log.splitlines() if 'parolanin altinda:' in x]
            check(f'{job}: {what}', code == 0 and went() == right and len(below) == presses and NET in below[0] and (presses == 1 or other in below[1]) and (not more or f'{NET} -> {other}' in log), f'{code} {went()} {below} {log[-700:]}')
    # another room is opened while the wallet still works for the first one: what was asked for there does not appear here, the password typed here stays, and the result is said
    for what, to, sent, sentence in [('the address of a recipient is looked up', 'somebody.jj', [], False), ('a message goes out', address, [['msg-send', NET, f'{NET}.json']], True)]:
        fresh()
        (work / 'slow-room').touch()
        code, log = picture(node.port, '--ozellik-dene', work / 'w.png', '--renk', 1, '--sekme', 0, '--bekle', 1500, '--ara', 4000, '--ana-bas', 1, '--parola-dene', 'attack-pass-1', '--sonuc', work / 'r.txt', '--cuzdan-programi', program,
                            '--alan1', to, '--alan2', 'hello', '--oda-degis', 3, seconds=120)
        end = [x for x in log.splitlines() if 'oda 3: parola ' in x]
        check(f'another room while {what}', code == 0 and went() == sent and len(end) == 1 and 'parola 3 harf' in end[0] and (not end[0].endswith('soz: ')) == sentence and address not in end[0], f'{code} {went()} {end} {log[-900:]}')


def strangers():
    """the picture speaks with its own node only, whoever the node names"""
    stranger = Node(lambda h, p, b: {'yukseklik': 9, 'tepe': 'bb'})
    at = f'http://127.0.0.1:{stranger.port}'

    def names_others(h, path, body):
        return {'/status': status(esler=[at]), '/peers': [at, {'url': at}], '/live': {'answering': 1, 'peers': [at]}, '/rules': {'network': NET}}.get(path, [])

    node = Node(names_others)
    code, _ = picture(node.port, '--izle', 12)
    check('a computer that the node names is not asked', code == 0 and any(p == '/status' for p, _ in node.asked) and not stranger.asked, f'{code} {stranger.asked[:3]}')

    def points_elsewhere(h, path, body):
        h.send_response(302)
        h.send_header('location', at + path)
        h.send_header('content-length', '0')
        h.end_headers()

    node = Node(points_elsewhere)
    code, _ = picture(node.port, '--izle', 6)
    check('an answer that points elsewhere is not followed', code == 0 and node.asked and not stranger.asked, f'{code} {stranger.asked[:3]}')
    check('no key goes to a node without a folder', not any('anahtar' in b for _, b in node.asked + stranger.asked))


def shows_its_icon_window(pid):
    from ctypes import wintypes as w
    user, out = ctypes.windll.user32, []

    def one(h, _):
        who, name = w.DWORD(), ctypes.create_unicode_buffer(80)
        user.GetWindowThreadProcessId(w.HWND(h), ctypes.byref(who))
        user.GetClassNameW(w.HWND(h), name, 80)
        if who.value == pid and name.value == 'JJTepsi':
            out.append(h)
        return True

    user.EnumWindows(ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)(one), 0)
    return bool(out)


def side_by_side():
    """a picture that is open already sends the second one away, but only the second one of the same folder: a trial beside this one does not end it"""
    folders = [work / 'side-a', work / 'side-b']
    long = []
    try:
        for f in folders:
            f.mkdir()
            long.append(subprocess.Popen([str(exe), 'picture', '--ag', '9', '--ag-klasor', str(f), '--takas-tam', '1', '--takas-dene', 'bekle:120000', '--gunluk', str(f / 'log.txt')], creationflags=IDLE))
            end = time.time() + 60
            while not (f / 'log.txt').exists() and time.time() < end:
                time.sleep(0.2)
        check('pictures of two folders are open side by side', all((f / 'log.txt').exists() for f in folders) and all(p.poll() is None for p in long))
        # the same folder, written in another way: this one goes, and the picture of that folder shows the window of its icon. Once for each folder:
        # whichever window Windows lists first, it is the wrong one for one of them
        for i, name in enumerate(('first', 'second')):
            code, log = picture(9, '--ag-klasor', str(folders[i]).upper() + '\\', '--takas-tam', 1, '--takas-dene', 'bekle:300')
            end = time.time() + 40  # a picture that is still drawing its room looks at messages after that
            while not shows_its_icon_window(long[i].pid) and time.time() < end:
                time.sleep(0.3)
            shown = [shows_its_icon_window(p.pid) for p in long]
            good = shown[i] and (i == 1 or not shown[1])
            check(f'another one of the {name} folder goes, and the picture of that folder shows itself', code == 0 and not log and all(p.poll() is None for p in long) and good, f'{code} {shown} {log[-300:]}')
    finally:
        for p in long:
            p.kill()
            p.wait()


def bad_answers():
    def comes_back(first):
        seen = []

        def answers(h, path, body):
            if path == '/status':
                seen.append(1)
                if len(seen) == 1:
                    return first(h)
                return status()
            return {'network': NET} if path == '/rules' else []

        return Node(answers)

    def drip(h):
        h.send_response(200)
        h.end_headers()
        while True:
            h.wfile.write(b' ')
            time.sleep(0.3)

    def endless(h):
        h.send_response(200)
        h.end_headers()
        while True:
            h.wfile.write(b' ' * 65536)

    for what, first in [('one byte at a time, without an end', drip), ('an answer without an end', endless)]:
        code, log = picture(comes_back(first).port, '--izle', 14)
        check(what + ': the next answer is read', code == 0 and 'cevap veriyor' in log, f'{code} {log[-300:]}')

    deep = b'[' * 200000
    rubbish = [
        b'', b'{', b'null', b'[]', b'"x"', deep, b'{"yukseklik":' + deep, b'\xff\xfe', b'{"yukseklik":1,"yukseklik":2}',
        json.dumps(status(yukseklik=10**30, bekleyen=-5, zarf=10**20, arz=-(10**25), sonZaman='x', agSaati=[], notes=[[], 1, {'text': 5}], kural=5, bakiye='x', finalityV2=[])).encode(),
        json.dumps(status(ad='\u202e' * 5000, version='%s%n' * 500, odul='a' * 100000, odulAdres='%s', kural={'network': '../../x' * 1000}, finalityV2={'halted': 'x' * 100000}, miner={'threads': -9})).encode(),
    ]
    turn = [0]

    def answers(h, path, body):
        turn[0] += 1
        return rubbish[turn[0] % len(rubbish)]

    code, log = picture(Node(answers).port, '--izle', 25, seconds=90)
    check('rubbish of every kind', code == 0 and turn[0] > len(rubbish), f'{code} {turn[0]} {log[-300:]}')


def news():
    """a message or a mail that comes while the picture runs is said; what was there at the start, or for another wallet, is not"""
    left = 86400 - time.time() % 86400
    if left < 300:  # the days are counted from one date, and it must not change on the way
        time.sleep(left + 1)
    keys = work / 'box.json'  # a keystore is only read for its address here
    wallet_of = lambda letter: keys.write_text(json.dumps({'adresler': [letter * 88]}))
    wallet_of('A')
    asked, rounds = [0], [0]  # how often the first mailbox was asked for; how many counts are finished
    last = hashlib.sha256(('jj-mail|' + 'B' * 88).encode()).hexdigest()[:24]  # the last thing a count asks for

    today = int(time.time()) // 86400
    day_of = {hashlib.sha256(f"jj-mail-day|{'B' * 88}|{d}".encode()).hexdigest()[:24]: d for d in range(today - 40, today + 7)}
    jumped = []  # the date was moved back, and mails of days were asked for that nobody had looked at before
    ahead = []  # the date lay ahead: wallet D is seen for the first time then; how many counts were finished at that moment, and when the date was right again
    late = []  # a day later, wallet D is counted anew and in full, and the node has got an old mail meanwhile
    first = [True]
    # wallet C is known on this computer: whatever the node has counts as new, however old it is
    (work / f"jj-okunan-{hashlib.sha256((NET + '|' + 'C' * 88).encode()).hexdigest()[:8]}.txt").write_text('0 1 1\n')

    def read_again():
        time.sleep(14)
        wallet_of('A')

    def answers(h, path, body):
        n = rounds[0]
        if path.startswith('/mailbox-of/'):
            asked[0] += 1
            return {'hata': 'none'} if asked[0] < 3 else {'govde': json.dumps({'kutu': 'B' * 88})}  # this node gets the mailbox later
        if path.startswith('/envelope/'):
            return [{'gecici': f'message {i}'} for i in ([0], [0, 1], [0, 1], [5, 6, 7], [5, 6, 7, 8])[min(n, 4)]]
        if path.startswith('/mail/'):
            day = day_of.get(path[6:])
            if day is not None and first[0]:  # a count begins with the present day
                first[0] = False
                if day == today + 5 and not ahead:
                    ahead.append(n)
                    wallet_of('D')
                if day == today and len(ahead) == 1:
                    ahead.append(n)
                if day == today + 1 and len(ahead) == 2:
                    late.append(n)
            if day == today - 10 and late:
                return [{'gecici': 'from ten days ago'}]
            if day is not None and day < today - 31:
                jumped.append(n)
                return [{'gecici': 'from long ago'}]
            if path.endswith(last):
                first[0] = True
                rounds[0] += 1
                if n == 1:  # for a moment the keystore cannot be read, and a mail comes meanwhile
                    keys.write_text('')
                    threading.Thread(target=read_again).start()
                if n == 2:
                    wallet_of('C')
            return [{'gecici': f'mail {i}'} for i in ([0], [0], [0, 1], [7, 8], [7, 8])[min(n, 4)] + ([9] if len(ahead) == 2 and n > ahead[1] else [])]
        return {'/rules': {'network': NET}, '/status': status(zarf=rounds[0], kural={'network': NET})}.get(path, {})

    code, log = picture(Node(answers).port, '--takas-tam', 1, '--takas-dene', 'bekle:100000;gun:-5;bekle:25000;gun:5;bekle:32000;gun:0;bekle:32000;gun:1;bekle:22000', '--kasa-yolu', keys, seconds=300)
    said = [line.split('] haber: ')[-1].split(' haber: ')[-1].strip() for line in log.splitlines() if ' haber: ' in line and 'takas' not in line]
    check('news: a message, then a mail, then a message for another wallet; not what was there before', code == 0 and rounds[0] >= 5 and said[:3] == ['1', '2', '1'], f'{code} {asked} {rounds} {said} {log[-700:]}')
    check('and the keystore was read while it was empty', 'kutu: cuzdan okunamadi' in log, log[-700:])
    check('and what is found after the date has jumped is no news', len(set(jumped)) > 0 and rounds[0] > max(jumped) + 1 and log.count('kutu: tarih atladi') == 3 and said[3:] in ([], ['2']), f'{said} {jumped} {rounds} {log[-700:]}')
    check('nor is an old mail that the node gets later, on a computer that never saw this box', late and rounds[0] > late[0] and said[3:] in ([], ['2']), f'{said} {late} {rounds} {log[-700:]}')
    counted = [x.rsplit('artti ', 1)[-1].strip() for x in log.splitlines() if 'kutu: artti ' in x]
    check('and the old one is not even counted as new', counted == ['1', '2', '1', '2'], f'{counted} {log[-700:]}')
    check('but a new mail is, also when the date lay ahead at the first look', len(ahead) == 2 and ahead[1] >= ahead[0] + 2 and rounds[0] > ahead[1] + 1 and said[3:] == ['2'], f'{said} {ahead} {rounds} {log[-700:]}')


    # the program starts with a date that lies ahead, and the date is right again before the node has the mailbox
    keys.write_text(json.dumps({'adresler': ['E' * 88]}))
    began, rounds[0] = time.time(), 0

    def early(h, path, body):
        gone = time.time() - began
        if gone < 8:
            return {}
        if path.startswith('/mailbox-of/'):
            asked.append(gone)
            return {'govde': json.dumps({'kutu': 'B' * 88})} if gone > 34 else {'hata': 'none'}
        if path.startswith('/mail/'):
            n = rounds[0]
            rounds[0] += path.endswith(last)
            return [{'gecici': f'mail {i}'} for i in range(1 + (n > 0))]
        if path.startswith('/envelope/'):
            return []
        return {'/rules': {'network': NET}, '/status': status(zarf=rounds[0], kural={'network': NET})}.get(path, {})

    asked.clear()
    code, log = picture(Node(early).port, '--takas-tam', 1, '--takas-dene', 'gun:5;bekle:24000;gun:0;bekle:38000', '--kasa-yolu', keys, seconds=120)
    said = [line.split('] haber: ')[-1].split(' haber: ')[-1].strip() for line in log.splitlines() if ' haber: ' in line and 'takas' not in line]
    check('nor is one lost when the date was put right before the first count', code == 0 and asked and min(asked) < 20 and rounds[0] > 1 and said == ['2'], f'{code} {asked[:3]} {rounds} {said} {log[-700:]}')


def planted_libraries():
    """a download folder can hold a library that is no library of ours"""
    d = work / 'downloads'
    d.mkdir()
    shutil.copy(exe, d / 'jjnet.exe')
    names = 'winhttp gdiplus version dwmapi uxtheme cryptbase cryptsp bcrypt ncrypt secur32 sspicli dnsapi iphlpapi mswsock userenv profapi wtsapi32 msimg32 winmm comctl32 dbghelp propsys textshaping windowscodecs apphelp schannel crypt32 ws2_32'
    for n in names.split():
        (d / (n + '.dll')).write_bytes(b'not a library')
    (d / 'rundll32.exe').write_bytes(b'not a program')
    p = subprocess.run([str(d / 'jjnet.exe'), '--version'], capture_output=True, creationflags=IDLE, timeout=60)
    check('libraries beside the program are not loaded: it starts', p.returncode == 0, hex(p.returncode & 0xFFFFFFFF))
    shown = work / 'planted.png'
    # off the screen: the whole picture with its icon, the swap desk and its text fields, and the watcher of the session; then a room
    for what, options in [('the picture and the swap desk', ('--takas-tam', '1', '--takas-dene', f'bekle:3000;resim:{shown}')), ('a room', ('--ozellik-dene', shown, '--renk', '0', '--bekle', '1500'))]:
        shown.unlink(missing_ok=True)
        try:
            code = subprocess.run([str(d / 'jjnet.exe'), 'picture', '--ag', '9', '--ag-klasor', str(work), *map(str, options)], creationflags=IDLE, timeout=120).returncode
        except subprocess.TimeoutExpired:
            code = -1
        check(f'nor when it opens {what}', code == 0 and shown.exists() and shown.stat().st_size > 10000, hex(code & 0xFFFFFFFF))


try:
    for attack in (nothing_on_the_screen, planted_libraries, its_own_rules, sites, requests, the_unnamed_chain, a_name_that_moves, the_place_changes, folders, strangers, side_by_side, bad_answers, news, closing):
        if len(sys.argv) < 3 or attack.__name__ in sys.argv[2:]:
            attack()
finally:
    shutil.rmtree(work, ignore_errors=True)
print('every attack came to nothing' if not bad else f'{bad} BAD')
sys.exit(bool(bad))
