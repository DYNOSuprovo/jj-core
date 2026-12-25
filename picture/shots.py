"""shots.py <jjnet.exe, a check build> <folder> [part of a name]: an image of every window of the picture and of the setup, in both languages.

For looking at all of them together, as before a release: nothing is judged here. Everything runs on a desktop of its own, which nobody sees. The node is a
small server in this file, the wallet a new one in a temporary folder, the swaps are sample lines; the 24 words in the images are the sample of the check
build. The setup is a page in a browser: it is taken with playwright and an installed Edge or Chrome, and left out if there is none.
<folder>/list.txt says of each image which state it shows and how it was made. Exit code 0: every image was made.
"""
import ctypes
import ctypes.wintypes as w
import http.server
import json
import os
import pathlib
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time

from PIL import Image

IDLE, NET, PASSWORD = 0x40, 'sample-test-1', 'sample-pass-1'
exe, out, only = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(sys.argv[2]).resolve(), sys.argv[3] if len(sys.argv) > 3 else ''
if '--ag-klasor\0'.encode('utf-16-le') not in exe.read_bytes():
    sys.exit('only a check build: the other one keeps its settings in the folder of the user')
out.mkdir(parents=True, exist_ok=True)
work = pathlib.Path(tempfile.mkdtemp(prefix='jj-shots-'))
os.environ.update(LOCALAPPDATA=str(work / 'state'), JJ_DATA=str(work))
user, gdi, kernel = (ctypes.WinDLL(x, use_last_error=True) for x in ('user32', 'gdi32', 'kernel32'))
user.CreateDesktopW.restype = w.HANDLE
user.CreateDesktopW.argtypes = [w.LPCWSTR, w.LPCWSTR, ctypes.c_void_p, w.DWORD, w.DWORD, ctypes.c_void_p]
user.SetThreadDesktop.argtypes = [w.HANDLE]
user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
user.GetClassNameW.argtypes = [w.HWND, w.LPWSTR, ctypes.c_int]
FOUND = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
user.EnumDesktopWindows.argtypes = [w.HANDLE, FOUND, w.LPARAM]
user.PrintWindow.argtypes = [w.HWND, w.HDC, w.UINT]
user.GetDC.argtypes, user.GetDC.restype, user.ReleaseDC.argtypes = [w.HWND], w.HDC, [w.HWND, w.HDC]
gdi.CreateCompatibleDC.argtypes, gdi.CreateCompatibleDC.restype = [w.HDC], w.HDC
gdi.CreateCompatibleBitmap.argtypes, gdi.CreateCompatibleBitmap.restype = [w.HDC, ctypes.c_int, ctypes.c_int], w.HBITMAP
gdi.SelectObject.argtypes, gdi.SelectObject.restype = [w.HDC, w.HGDIOBJ], w.HGDIOBJ
gdi.GetBitmapBits.argtypes = [w.HBITMAP, w.LONG, ctypes.c_void_p]
gdi.DeleteObject.argtypes, gdi.DeleteDC.argtypes = [w.HGDIOBJ], [w.HDC]
kernel.SetErrorMode(3)
user.SetProcessDPIAware()
DESK = f'jj-shots-{os.getpid()}'
desk = user.CreateDesktopW(DESK, None, None, 0, 0x10000000, None)
assert desk and user.SetThreadDesktop(desk), ctypes.get_last_error()
listed, missing = [], []


LEFT_OUT = """No image, because the check build has no way there yet:
    the box that refuses a folder; the boxes of Windows that choose a file or a folder; a site that was chosen, and its upload
    the balloons beside the clock; a room while the wallet works
    the terms of taking an offer; an offer of the own that stands; the desk after a refused step
No image, because a real node would have to start: the last page of the setup.
"""


# ---- the node, as this file wants it
def now():
    return int(time.time() * 1000)


NODE = {}


def node_is(**more):
    """what /status and the other answers are from here on"""
    NODE.clear()
    NODE.update(more)


def answer(path, body):
    rules = {'network': NET, 'minFee': 100000, 'feeHeight': 1, 'nameCommitHeight': 1, 'transferHeight': 1}
    if NODE.get('opening'):
        return 503, {'hata': 'opening'}
    if path == '/rules':
        return 200, rules
    if path == '/status':
        return 200, {'yukseklik': 4182, 'tepe': 'ab' * 32, 'ad': 'sample', 'version': '0.2.0', 'rulesHash': 'cd' * 32, 'kural': rules, 'arz': 418200000000, 'mining': False,
                     'esSayisi': 4, 'sonZaman': now() - 240000, 'agSaati': now(), 'bekleyen': 2, 'zarf': 37, 'mailSayisi': 12, 'adresKutu': 5, 'siteIstek': 9, 'kilitYuksekligi': 4180,
                     'bakiye': {'aa': 5000000000, 'bb': 120000000, 'cc': 77000000}, 'miners': {}, **NODE.get('status', {})}
    if path.startswith('/name/'):
        return 200, {'bos': True, 'fiyat': 100000000}
    return 200, {'/offers': {'offers': []}, '/live': {'answering': ['a', 'b', 'c', 'd'], 'mined': 3, 'earned': 300000000,
                 'blocks': [{'height': 4182 - k, 'time': now() - k * 60000, 'paid': None if k % 4 else 100000000} for k in range(20)]}, '/name-list': ['ornek', 'defter', 'pazar', 'mektup'], '/pending': []}.get(path, {})


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = self.rfile.read(int(self.headers.get('content-length') or 0)).decode()
        code, a = answer(self.path, body)
        a = json.dumps(a).encode()
        try:
            self.send_response(code)
            self.send_header('content-length', str(len(a)))
            self.end_headers()
            self.wfile.write(a)
        except OSError:
            pass

    do_POST = do_GET

    def log_message(self, *_):
        pass


server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
server.daemon_threads = True
threading.Thread(target=server.serve_forever, daemon=True).start()
ANSWERS = server.server_address[1]
with socket.socket() as s:  # a port at which nobody answers
    s.bind(('127.0.0.1', 0))
    NOBODY = s.getsockname()[1]


# ---- the program, on the desktop that nobody sees
class STARTUPINFO(ctypes.Structure):
    _fields_ = [('cb', w.DWORD), ('r', w.LPWSTR), ('desktop', w.LPWSTR), ('title', w.LPWSTR), *[(f'n{i}', w.DWORD) for i in range(8)], ('show', w.WORD), ('r2', w.WORD), ('r3', ctypes.c_void_p),
                ('i', w.HANDLE), ('o', w.HANDLE), ('e', w.HANDLE)]


class PROCESS(ctypes.Structure):
    _fields_ = [('process', w.HANDLE), ('thread', w.HANDLE), ('pid', w.DWORD), ('tid', w.DWORD)]


def start(*options):
    s, p = STARTUPINFO(), PROCESS()
    s.cb, s.desktop = ctypes.sizeof(s), DESK
    line = subprocess.list2cmdline([str(exe), 'picture', *map(str, options)])
    if not kernel.CreateProcessW(None, ctypes.create_unicode_buffer(line), None, None, False, IDLE, None, str(work), ctypes.byref(s), ctypes.byref(p)):
        raise ctypes.WinError(ctypes.get_last_error())
    return p


def stop(p, seconds):
    """its exit code, or None if it had to be ended"""
    code = w.DWORD()
    late = kernel.WaitForSingleObject(w.HANDLE(p.process), int(seconds * 1000))
    if late:
        kernel.TerminateProcess(w.HANDLE(p.process), 1)
        kernel.WaitForSingleObject(w.HANDLE(p.process), 5000)
    kernel.GetExitCodeProcess(w.HANDLE(p.process), ctypes.byref(code))
    kernel.CloseHandle(w.HANDLE(p.process))
    kernel.CloseHandle(w.HANDLE(p.thread))
    return None if late else code.value


def window(pid, name, seconds=20):
    end, got = time.time() + seconds, []

    def one(h, _):
        who, text = w.DWORD(), ctypes.create_unicode_buffer(80)
        user.GetWindowThreadProcessId(h, ctypes.byref(who))
        user.GetClassNameW(h, text, 80)
        if who.value == pid and text.value == name and user.IsWindowVisible(h):
            got.append(h)
        return True

    while time.time() < end and not got:
        user.EnumDesktopWindows(desk, FOUND(one), 0)
        time.sleep(0.1)
    return got[0] if got else None


def draw(h, file):
    r = w.RECT()
    user.GetWindowRect(h, ctypes.byref(r))
    size = r.right - r.left, r.bottom - r.top
    screen = user.GetDC(None)
    dc, bits = gdi.CreateCompatibleDC(screen), gdi.CreateCompatibleBitmap(screen, *size)
    old = gdi.SelectObject(dc, bits)
    user.PrintWindow(h, dc, 2)
    gdi.SelectObject(dc, old)
    data = ctypes.create_string_buffer(size[0] * size[1] * 4)
    gdi.GetBitmapBits(bits, len(data), data)
    gdi.DeleteObject(bits)
    gdi.DeleteDC(dc)
    user.ReleaseDC(None, screen)
    Image.frombuffer('RGB', size, data, 'raw', 'BGRX', 0, 1).save(file)


# ---- one image in each language
def note(name, state, how, files):
    for f in files:
        good = f.exists() and len(Image.open(f).convert('L').getcolors(256) or range(999)) > 3  # one colour: nothing was drawn
        listed.append(f'{f.name}\n    {state}\n    {how}')
        if not good:
            missing.append(f.name)
        print('ok ' if good else 'BAD', f.name, flush=True)


def wanted(name):
    return only in name


def shot(name, state, *options, port=None, seconds=90):
    """`{}` in the options: the image. options as on the command line of the check build"""
    if not wanted(name):
        return
    files = []
    for language in ('tr', 'en'):
        f = out / f'{name}.{language}.png'
        f.unlink(missing_ok=True)
        home = fresh()
        stop(start('--ag', ANSWERS if port is None else port, '--ag-klasor', home, '--dil', language, '--gunluk', home / 'log.txt',
                   *[str(o).replace('{}', str(f)) for o in options]), seconds)
        files.append(f)
    note(name, state, ' '.join(re.sub(r'\S*jj-shots-\w+', '...', str(o)) for o in options), files)


def opened(name, state, how, act, opens, port=None, options=None):
    """the whole program, and what one message to its window opens"""
    if not wanted(name):
        return
    files = []
    for language in ('tr', 'en'):
        f = out / f'{name}.{language}.png'
        f.unlink(missing_ok=True)
        home = fresh()
        p = start(*(options(home) if options else ('--ag', ANSWERS if port is None else port)), '--ag-klasor', home, '--dil', language)
        try:
            main = window(p.pid, 'JJYasayanResimDeneme')
            time.sleep(2.5)
            if main:
                act(main)
                if (h := window(p.pid, opens)):
                    before = None  # a menu fills itself line by line
                    for _ in range(20):
                        time.sleep(1)
                        draw(h, f)
                        if before == (before := f.read_bytes()):
                            break
        finally:
            stop(p, 0)
        files.append(f)
    note(name, state, how, files)


def fresh():
    """a folder of its own for the settings, so that no image depends on the one before"""
    home = pathlib.Path(tempfile.mkdtemp(prefix='jj-shots-home-', dir=work))
    return home


# ---- samples
def file(name, text):
    f = work / name
    f.write_text(text if isinstance(text, str) else json.dumps(text), encoding='utf-8')
    return f


def wallet(*command):
    r = {'parola': PASSWORD, 'kalan': list(command), 'sec': {'keystore': str(KEYS), 'network': NET}}
    return subprocess.run([str(exe)], input=json.dumps(r).encode(), capture_output=True, creationflags=IDLE, timeout=120, env={**os.environ, 'JJ_INPUT': 'json'})


KEYS = work / 'k.json'
assert wallet('create').returncode == 0
ME, OTHER = (wallet('address', n).stdout.decode().strip() for n in ('0', '1'))
WITH_WALLET = ('--kasa-yolu', KEYS)
DAY = 86400000


def money(n, coin):
    places = {'JJ': 8, 'NIM-test': 5, 'XRP-test': 6}[coin]
    return {'coin': coin, 'units': round(n * 10 ** places), 'places': places}


def offer(k, sells, jj, least, other, coin='NIM-test'):
    return {'id': f'{k:02x}' * 32, 'maker': OTHER, 'slot': k, 'sellsJJ': sells, 'jj': money(jj, 'JJ'), 'least': money(least, 'JJ'), 'other': money(other, coin), 'until': now() + (k + 1) * 3 * 3600000}


def swap(k, state, buys, jj, other, **more):
    return {'id': f'{k:02x}' * 32, 'buysJJ': buys, 'jj': money(jj, 'JJ'), 'other': money(other, 'NIM-test'), 'state': state, 'until': now() + 2 * 3600000, **more}


NIM = 'NQ07' + '0' * 32
TERMS = {'terms': 'ef' * 32, 'swap': '07' * 32, 'with': OTHER, 'until': now() + 2 * 3600000, 'mayDecline': True}
LOCK_JJ = {**TERMS, 'step': 'lock-jj', 'give': money(5, 'JJ'), 'get': money(70, 'NIM-test'), 'fee': money(0.001, 'JJ'), 'otherFeeEach': None, 'getAt': NIM, 'paysFrom': NIM,
           'coinsThere': True, 'lockedForMs': 12 * 3600000, 'otherLockedForMs': 6 * 3600000}
LOCK_COINS = {**TERMS, 'step': 'lock-coins', 'give': money(70, 'NIM-test'), 'get': money(5, 'JJ'), 'giveTo': NIM, 'claimFeeUpTo': money(0.001, 'JJ'), 'claimFeeAtMost': money(0.01, 'JJ'),
              'otherFeeEach': None, 'lockedForMs': 6 * 3600000, 'mustBeOnWithinMs': 3 * 3600000, 'mayDecline': False}


def state(**more):
    return {'type': 'state', 'swaps': [], 'ended': [], 'questions': [], 'offers': [], 'trouble': None, **more}


def lines(name, *l):
    return file(name, ''.join(json.dumps(x, separators=(',', ':')) + '\n' for x in l))


BOARD = lines('board.txt', {'type': 'offers', 'offers': [offer(1, True, 20, 5, 280), offer(2, False, 50, 10, 650), offer(3, True, 8, 8, 12.5, 'XRP-test')]})
HERE = lines('here.txt', state())
OPEN = lines('open.txt', state(swaps=[swap(7, 'jj-locked', False, 5, 70, onAgain={'by': now() + 5 * 3600000, 'withinMs': 3 * 3600000, 'elseLost': True}), swap(8, 'waiting-for-answer', True, 3, 42)],
                               ended=[swap(9, 'declined', True, 2, 28)]))
ASKED_JJ, ASKED_COINS = lines('ask1.txt', state(questions=[LOCK_JJ], swaps=[swap(7, 'asked', False, 5, 70)])), lines('ask2.txt', state(questions=[LOCK_COINS], swaps=[swap(7, 'answered', True, 5, 70)]))
HISTORY = file('history.txt', f'''2026-12-25 09:12  received  12,5 JJ  {OTHER}  -  account 0  final
2026-12-24 21:40  sent  3,25 JJ  {OTHER}  fee 0,001 JJ  account 0  final
2026-12-24 18:05  earned  8 JJ  8 blocks, 3 found  -  account 0  final
2026-12-23 11:30  name  1 JJ  ornek.jj  fee 0,001 JJ  account 0  final
waiting  sent  0,5 JJ  {OTHER}  fee 0,001 JJ  account 1  waiting
blocks 1182 to 4182
''')
BALANCE = file('balance.txt', f'''account 0  {ME[:10]}…{ME[-6:]}  128,45 JJ  (confirmed 120,00 · pending 8,45)
account 1  {OTHER[:10]}…{OTHER[-6:]}  0,00 JJ
chain height 4182
''')
(work / 'names.txt').write_text('ornek.jj  (account 0)  341 days\ndefterim.jj  (account 0)  12 days\n')
NAMES = file('names.cmd', f'@type "{work / "names.txt"}"\n')  # a wallet program that has two names, whatever it is asked
MESSAGES = file('messages.txt', [{'kimdenJj': OTHER, 'kimdenAd': 'ornek.jj', 'zaman': now() - DAY, 'imzaTamam': True, 'metin': 'Yarın saat onda görüşelim mi?'},
                                 {'kimdenJj': '', 'kimdenAd': '', 'zaman': now() - 3600000, 'imzaTamam': False, 'metin': 'Bu mesajın göndereni belli değil.'}])
MAILS = file('mails.txt', [{'kimdenJj': OTHER, 'kimdenAd': 'defter.jj', 'zaman': now() - 2 * DAY, 'imzaTamam': True, 'konu': 'Aylık özet', 'metin': 'Merhaba,\n\nbu ayın özeti hazır.\n\nİyi günler.'},
                           {'kimdenJj': OTHER, 'kimdenAd': 'ornek.jj', 'zaman': now() - 7200000, 'imzaTamam': True, 'konu': 'Yarınki toplantı', 'metin': 'Saat on uygun mu?\n' * 30}])

# ---- the picture, its menu, the window of its icon
RIGHT, ICON, LEFT = 0x205, 0x8007, 0x202


def menu(h):
    r = w.RECT()
    user.GetWindowRect(h, ctypes.byref(r))
    user.PostMessageW(h, RIGHT, 0, ((r.bottom - r.top) // 2) << 16 | (r.right - r.left) // 2)


node_is()
shot('01-picture', 'the picture; its node answers', '--kare', '{}', '--sure', 6)
shot('01-picture-no-node', 'the picture; nobody answers at the port', '--kare', '{}', '--sure', 6, port=NOBODY)
opened('02-menu', 'right click; the node answers', 'message: right click', menu, '#32768')
opened('02-menu-no-node', 'right click; nobody answers', 'message: right click', menu, '#32768', port=NOBODY)
opened('03-icon', "left click on the icon beside the clock; the node answers", 'message: click on the icon', lambda h: user.PostMessageW(h, ICON, 0, LEFT), 'JJTepsi')
opened('03-icon-no-node', 'the same; nobody answers', 'message: click on the icon', lambda h: user.PostMessageW(h, ICON, 0, LEFT), 'JJTepsi', port=NOBODY)

# ---- the state of the network
shot('04-network', 'the state of the network; all is well', '--durum-pencere-dene', '{}')
shot('04-network-no-node', 'the same; nobody answers', '--durum-pencere-dene', '{}', port=NOBODY)
for name, what, more in [('alone', 'no other computer', {'status': {'esSayisi': 0}}), ('no-blocks', 'no block for three hours', {'status': {'sonZaman': now() - 3 * 3600000}}),
                         ('opening', 'the node is starting', {'opening': True}), ('clock', 'the clock of the computer is wrong', {'status': {'clockWarning': 'x'}})]:
    node_is(**more)
    shot(f'04-network-{name}', f'the same; {what}', '--durum-pencere-dene', '{}')
node_is()

# ---- a wallet is made
for kind, what in [('sec', 'the first question'), ('kelime', 'the 24 words (a sample)'), ('sina', 'some of the words are asked'), ('parola', 'the password'), ('var', 'words from a file, two passwords that differ'),
                   ('goster', 'the same, passwords shown'), ('birak', 'a file was dropped on it'), ('bitti', 'the wallet is there')]:
    shot(f'05-wallet-{kind}', f'making a wallet: {what}', '--pencere-dene', '{}', '--kapi-pencere-tur', kind)

# ---- the rooms. --renk: the colour, --sekme: the tab
ROOMS = [('jj', ['send', 'balance', 'history', 'mining', 'swaps'], {1: BALANCE, 2: HISTORY}), ('messages', ['write', 'list'], {1: MESSAGES}), ('mail', ['write', 'list'], {1: MAILS}),
         ('names', ['buy', 'page', 'folder', 'open', 'hand-over'], {})]
for colour, (room, tabs, lists) in enumerate(ROOMS):
    shot(f'1{colour}-{room}-no-wallet', f'the room of {room}: there is no wallet yet', '--ozellik-dene', '{}', '--renk', colour)
    shot(f'1{colour}-{room}-no-node', f'the room of {room}: nobody answers', '--ozellik-dene', '{}', '--renk', colour, *WITH_WALLET, port=NOBODY)
    for k, tab in enumerate(tabs):
        shot(f'1{colour}-{room}-{tab}', f'the room of {room}, {tab}; a new wallet, nothing in it', '--ozellik-dene', '{}', '--renk', colour, '--sekme', k, *WITH_WALLET)
    for k, sample in lists.items():
        shot(f'1{colour}-{room}-{tabs[k]}-full', f'the room of {room}, {tabs[k]}; sample lines', '--ozellik-dene', '{}', '--renk', colour, '--sekme', k, '--liste-dene', sample, *WITH_WALLET)
        if room in ('messages', 'mail'):
            shot(f'1{colour}-{room}-opened', f'the room of {room}: one is opened', '--ozellik-dene', '{}', '--renk', colour, '--sekme', k, '--liste-dene', sample, '--satir-ac', 0, *WITH_WALLET)
            shot(f'1{colour}-{room}-answer', f'the room of {room}: an answer to it is begun', '--ozellik-dene', '{}', '--renk', colour, '--sekme', k, '--liste-dene', sample, '--satir-ac', int(room == 'messages'), '--cevap', 1,
                 *WITH_WALLET)
shot('13-names-full', 'the room of names; two names', '--ozellik-dene', '{}', '--renk', 3, '--cuzdan-programi', NAMES, *WITH_WALLET)
SEND = ('--ozellik-dene', '{}', '--renk', 0, *WITH_WALLET, '--ana-bas', 1, '--alan1', OTHER, '--alan2', '1.5', '--sonuc', work / 'r.txt')
shot('10-jj-wrong-password', 'sending with a wrong password', *SEND, '--parola-dene', 'not-the-password', '--onay-dene', 'dogru')
shot('10-jj-no-password', 'sending without a password', *SEND)
node_is(status={'mining': True})
shot('10-jj-mining-on', 'the node mines', '--ozellik-dene', '{}', '--renk', 0, '--sekme', 3, *WITH_WALLET)
node_is()

# ---- the windows that ask for a yes
if wanted('20-last-check'):
    files = []
    for language in ('tr', 'en'):
        f = out / f'20-last-check.{language}.png'
        f.unlink(missing_ok=True)
        stop(start('--ag', ANSWERS, '--ag-klasor', fresh(), '--dil', language, *[str(x).replace('{}', str(work / 'x.png')) for x in SEND], '--parola-dene', PASSWORD, '--onay-dene', 'vazgec', '--onay-resim', f), 120)
        files.append(f)
    note('20-last-check', 'the last check before JJ are sent', '--ana-bas 1 --onay-dene vazgec --onay-resim', files)
shot('21-fee', 'the question about a higher fee', '--ucret-pencere-dene', '{}')
for kind, what in [('ode', 'a payment'), ('imzala', 'a signature'), ('kimlik', 'a login'), ('oku', 'to read the mail'), ('mail', 'to send a mail'), ('uzun', 'to send a long mail'), ('adres', 'to send a mail to an address')]:
    shot(f'22-site-{kind}', f'a site asks for {what}', '--kapi-pencere-dene', '{}', '--kapi-pencere-tur', kind)
(work / 'works.py').write_text(f"""import json, sys, time
record = json.loads(sys.stdin.buffer.read())
if record['sec'].get('expect-network') == '?':
    print('ERROR: --expect-network needs the name of a network')
    sys.exit(1)
if record['kalan'][0] in ('address', 'resolve'):
    print({ME!r})
time.sleep(20 if record['kalan'][0] == 'name-register' else 0)
""")
KEYS_AT_WORK = file('works.cmd', f'@"{sys.executable}" "{work / "works.py"}"\n')  # a wallet program that takes its time to buy a name
shot('23-closing-at-work', 'closed while a name is bought', '--takas-tam', 1, '--takas-dene', 'isim:abcde;kapat;bekle:900;kapan:474:{};cikti', '--parola-dene', PASSWORD, *WITH_WALLET, '--cuzdan-programi',
     KEYS_AT_WORK, '--onay-dene', 'dogru')
# a folder that somebody else made, as by a double click on jjnet beside it. The program is ended while its question stands there: nothing is answered


def with_folder(home):
    folder = home / 'zincir-9'
    folder.mkdir()
    (folder / 'rules.json').write_text(json.dumps({'network': NET, 'minFee': 100000, 'seeds': ['http://127.0.0.1:4']}))
    (folder / 'join.json').write_text(json.dumps({'node': {'port': str(NOBODY)}}))
    return '--ilk-klasor', folder, '--ilk-kapi', NOBODY


opened('24-folder-question', 'a folder of somebody else: may its node be started', '--ilk-klasor, the window that asks', lambda h: None, 'JJSoru', options=with_folder)
shot('23-closing', 'the picture is closed while its node runs', '--kapan-dene', '{}')

# ---- swaps
DESK_OPTIONS = ('--parola-dene', PASSWORD, *WITH_WALLET)


def desk_shot(name, what, steps, **more):
    shot(f'30-swap-{name}', f'swaps: {what}', '--takas-dene', steps, *DESK_OPTIONS, **more)


desk_shot('board-empty', 'no offer yet', 'bekle:2500;resim:{}')
desk_shot('board', 'three offers', f'bekle:2500;besle:{BOARD};bekle:300;resim:{{}}')
desk_shot('take', 'one offer is chosen', f'bekle:2500;besle:{HERE};besle:{BOARD};bekle:300;dugme:640;bekle:300;resim:{{}}')
desk_shot('offer-form', 'an offer of the own', 'bekle:2500;dugme:603;bekle:300;yaz:0:20;yaz:1:280;resim:{}')
desk_shot('own-empty', 'the own swaps, none', 'bekle:2500;dugme:602;bekle:300;resim:{}')
desk_shot('own', 'one locked, one that waits, one that is over', f'bekle:2500;dugme:602;besle:{OPEN};bekle:300;resim:{{}}')
desk_shot('yes-lock-jj', 'the yes of the seller', f'bekle:2500;dugme:602;besle:{ASKED_JJ};bekle:300;dugme:640;bekle:300;resim:{{}}')
desk_shot('yes-lock-coins', 'the yes of the buyer', f'bekle:2500;dugme:602;besle:{ASKED_COINS};bekle:300;dugme:640;bekle:300;resim:{{}}')
desk_shot('leave-locked', 'closed while a swap is locked', f'bekle:2500;dugme:602;besle:{OPEN};bekle:300;dugme:606;bekle:300;resim:{{}}')
desk_shot('no-node', 'nobody answers', 'bekle:2500;resim:{}', port=NOBODY)


# ---- the setup
def setup():
    try:
        from playwright.sync_api import sync_playwright
        play = sync_playwright().start()
    except Exception as e:
        print('left out: the setup, there is no playwright:', e)
        return
    try:
        browser = next((b for c in ('msedge', 'chrome') if (b := launch(play, c))), None)
        if not browser:
            print('left out: the setup, there is no browser')
            return
        for language in ('tr', 'en'):
            p = subprocess.Popen([str(exe), 'setup', '--no-open'], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, creationflags=IDLE | 0x08000000, env={**os.environ, 'USERPROFILE': str(work / f'home-{language}')})
            try:
                address = next(m[0] for l in p.stdout if (m := re.search(rb'http://127\.0\.0\.1:\d+/\S*#\S+', l))).decode()
                page = browser.new_page(locale={'tr': 'tr-TR', 'en': 'en-US'}[language], viewport={'width': 1200, 'height': 900})
                page.goto(address)
                page.wait_for_selector('#s0.open')

                def take(name, state):
                    page.wait_for_timeout(700)
                    f = out / f'40-setup-{name}.{language}.png'
                    page.screenshot(path=str(f), full_page=True)
                    note(name, 'the setup: ' + state, 'jjnet setup --no-open, page in a browser', [f])

                def go(step):
                    page.click('#next')
                    page.wait_for_selector(f'#s{step}.open')

                def kind(value):
                    page.locator(f'label:has(input[name=kind][value={value}])').click()

                take('1-network', 'which network')
                kind('new')
                take('1-new', 'a new network')
                kind('rules')
                take('1-join', 'a network by its rules')
                go(1)
                page.fill('#dir', str(work / f'setup-{language}'))
                take('2-folder', 'which folder')
                go(0)
                take('3-refused', 'the network has to be joined by its rules, and none were given')
                kind('new')
                page.fill('#newName', 'sample-test-1')
                go(1)
                go(2)
                take('3-check', 'what will be done')
                page.close()
            finally:
                p.kill()  # before the last step: no node is started here
        browser.close()
    finally:
        play.stop()


def launch(play, channel):
    try:
        return play.chromium.launch(channel=channel, headless=True)
    except Exception:
        return None


if wanted('40-setup'):
    setup()

for f in [*out.glob('*.png.txt'), *out.glob('*.png.ornek.txt')]:  # what the check build writes beside two of them
    f.unlink()
if not only:
    (out / 'list.txt').write_text('Each image: its state, and how it was made (options of the check build).\nprogram: ' + subprocess.run([str(exe), 'version'], capture_output=True, text=True).stdout.strip()
                                  + '\n\n' + '\n'.join(listed) + '\n\n' + LEFT_OUT, encoding='utf-8')
server.shutdown()
shutil.rmtree(work, ignore_errors=True)
print(f'{len(listed)} images' + (f', not made: {missing}' if missing else ''))
sys.exit(bool(missing))
